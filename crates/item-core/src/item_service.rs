//! 改题、提交、分支、标签、回溯与合并请求的业务编排。
//! 只依赖 ports traits 与 domain 纯函数，零 FFI、零具体存储实现。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use drafftink_contracts::{Actor, ActorRole};
use item_domain::{
    apply_changes, compute_commit_hash, compute_tree_hash, content_hash, merge3, merge_base,
    resolve, revert_entries, MergeOptions, MergeOutcome,
};
use item_ports::{
    BlobKind, BlobRecord, Clock, CommitRecord, GitStore, IdGenerator, ItemContent, ItemError,
    ItemRecord, MergeConflict, MergeRequest, MrId, MrStatus, MrStore, ObjectHash, RefRecord,
    ReflogRecord, Repo, RepoId, RepoStore, SchoolId, StableId, TreeRecord,
};

/// 一次合并计算的中间结果。冲突题保留 per-item outcome，供人工决议后重写 blob。
struct MergeComputation {
    entries: BTreeMap<StableId, ObjectHash>,
    conflicts: Vec<MergeConflict>,
    outcomes: BTreeMap<StableId, MergeOutcome>,
}

pub struct ItemService<R, G, M, C, I>
where
    R: RepoStore,
    G: GitStore,
    M: MrStore,
    C: Clock,
    I: IdGenerator,
{
    repos: Arc<R>,
    git: Arc<G>,
    mr_store: Arc<M>,
    clock: Arc<C>,
    ids: Arc<I>,
}

impl<R, G, M, C, I> ItemService<R, G, M, C, I>
where
    R: RepoStore,
    G: GitStore,
    M: MrStore,
    C: Clock,
    I: IdGenerator,
{
    pub fn new(repos: Arc<R>, git: Arc<G>, mr_store: Arc<M>, clock: Arc<C>, ids: Arc<I>) -> Self {
        Self {
            repos,
            git,
            mr_store,
            clock,
            ids,
        }
    }

    /// 创建题库并初始化默认分支（空 tree 的根 commit + ref）。
    /// 保证新建库后可直接录题，无需先手工建分支。
    pub async fn create_repo(&self, actor: &Actor, repo: &Repo) -> Result<(), ItemError> {
        Self::ensure_write(actor, &repo.school_id)?;
        if repo.repo_id.trim().is_empty() || repo.default_branch.trim().is_empty() {
            return Err(ItemError::InvalidArgument);
        }
        self.repos.create_repo(repo).await?;
        if self
            .git
            .get_ref(&repo.school_id, &repo.repo_id, &repo.default_branch)
            .await?
            .is_some()
        {
            return Ok(());
        }
        self.write_commit(
            &repo.school_id,
            &repo.repo_id,
            &repo.default_branch,
            Vec::new(),
            BTreeMap::new(),
            actor,
            "初始化题库",
            None,
        )
        .await?;
        Ok(())
    }

    /// 生成新的题目 stable_id；由注入的 IdGenerator 提供，调用方不碰具体 ID 实现。
    pub fn new_stable_id(&self) -> StableId {
        self.ids.new_id()
    }

    fn ensure_write(actor: &Actor, school_id: &SchoolId) -> Result<(), ItemError> {
        if !actor.scope.allows_school(school_id) {
            return Err(ItemError::ScopeDenied);
        }
        let allowed = matches!(
            actor.role,
            ActorRole::Teacher
                | ActorRole::ClassTeacher
                | ActorRole::Dean
                | ActorRole::SchoolAdmin
                | ActorRole::AssetAdmin
        );
        if !allowed {
            return Err(ItemError::ScopeDenied);
        }
        Ok(())
    }

    async fn base_entries(
        &self,
        school_id: &SchoolId,
        commit_hash: Option<&ObjectHash>,
    ) -> Result<BTreeMap<StableId, ObjectHash>, ItemError> {
        let Some(hash) = commit_hash else {
            return Ok(BTreeMap::new());
        };
        let Some(commit) = self.git.get_commit(school_id, hash).await? else {
            return Err(ItemError::NotFound);
        };
        let Some(tree) = self.git.get_tree(school_id, &commit.tree_hash).await? else {
            return Err(ItemError::NotFound);
        };
        Ok(tree.entries)
    }

    /// 全部对象先算好，再按依赖顺序写入；PG adapter 负责把整组写进一个事务。
    /// 参数都是提交事务的必要上下文；对外 API 已收窄为 commit / merge_mr。
    #[allow(clippy::too_many_arguments)]
    async fn write_commit(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        ref_name: &str,
        parents: Vec<ObjectHash>,
        entries: BTreeMap<StableId, ObjectHash>,
        actor: &Actor,
        message: &str,
        expected_old: Option<&ObjectHash>,
    ) -> Result<CommitRecord, ItemError> {
        let now = self.clock.now();
        let tree_hash = compute_tree_hash(&entries);
        self.git
            .put_tree(&TreeRecord {
                hash: tree_hash.clone(),
                school_id: school_id.clone(),
                entries,
                created_at: now,
            })
            .await?;

        let hash = compute_commit_hash(&tree_hash, &parents, &actor.id, message, now);
        let commit = CommitRecord {
            hash: hash.clone(),
            school_id: school_id.clone(),
            repo_id: repo_id.clone(),
            tree_hash: tree_hash.clone(),
            parent_hashes: parents,
            author: actor.id.clone(),
            message: message.to_owned(),
            created_at: now,
        };
        self.git.put_commit(&commit).await?;

        let reference = RefRecord {
            school_id: school_id.clone(),
            repo_id: repo_id.clone(),
            name: ref_name.to_owned(),
            target_hash: hash.clone(),
            is_branch: true,
            protected: false,
            updated_at: now,
        };
        // set_ref 必须 CAS：并发提交不能互相覆盖（保护分支除外由 MR 流程单独控制）。
        match self.git.get_ref(school_id, repo_id, ref_name).await? {
            Some(existing) => {
                let next = RefRecord {
                    protected: existing.protected,
                    ..reference
                };
                self.git.set_ref(&next, expected_old).await?;
                self.git
                    .append_reflog(&ReflogRecord {
                        school_id: school_id.clone(),
                        repo_id: repo_id.clone(),
                        ref_name: ref_name.to_owned(),
                        old_hash: Some(existing.target_hash.clone()),
                        new_hash: hash.clone(),
                        actor: actor.id.clone(),
                        reason: message.to_owned(),
                        created_at: now,
                    })
                    .await?;
            }
            None => {
                self.git.set_ref(&reference, expected_old).await?;
                self.git
                    .append_reflog(&ReflogRecord {
                        school_id: school_id.clone(),
                        repo_id: repo_id.clone(),
                        ref_name: ref_name.to_owned(),
                        old_hash: None,
                        new_hash: hash.clone(),
                        actor: actor.id.clone(),
                        reason: message.to_owned(),
                        created_at: now,
                    })
                    .await?;
            }
        }
        Ok(commit)
    }

    /// 本地 / 服务端提交。受保护分支禁止直推，必须走 MR。
    pub async fn commit(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        repo_id: &RepoId,
        branch: &str,
        message: &str,
        changes: &[(StableId, Option<ItemContent>)],
    ) -> Result<CommitRecord, ItemError> {
        Self::ensure_write(actor, school_id)?;
        if changes.is_empty() || message.trim().is_empty() {
            return Err(ItemError::InvalidArgument);
        }
        let Some(reference) = self.git.get_ref(school_id, repo_id, branch).await? else {
            return Err(ItemError::NotFound);
        };
        if reference.protected || !reference.is_branch {
            return Err(ItemError::BranchProtected);
        }
        self.repos
            .get_repo(school_id, repo_id)
            .await?
            .ok_or(ItemError::NotFound)?;

        let base = self
            .base_entries(school_id, Some(&reference.target_hash))
            .await?;
        let mut change_set = Vec::with_capacity(changes.len());
        for (stable_id, content) in changes {
            match content {
                Some(content) => {
                    let value = content.to_value();
                    let hash = content_hash(&value);
                    self.git
                        .put_blob(&BlobRecord {
                            hash: hash.clone(),
                            school_id: school_id.clone(),
                            kind: BlobKind::Item,
                            content: value,
                            created_at: self.clock.now(),
                        })
                        .await?;
                    change_set.push((stable_id.clone(), Some(hash.clone())));
                    self.repos
                        .write_item(&ItemRecord {
                            stable_id: stable_id.clone(),
                            repo_id: repo_id.clone(),
                            school_id: school_id.clone(),
                            current_blob: hash,
                        })
                        .await?;
                }
                None => change_set.push((stable_id.clone(), None)),
            }
        }
        let entries = apply_changes(&base, &change_set);
        let old = reference.target_hash.clone();
        self.write_commit(
            school_id,
            repo_id,
            branch,
            vec![old.clone()],
            entries,
            actor,
            message,
            Some(&old),
        )
        .await
    }

    /// 创建分支零内容复制，只插入一个指向当前 commit 的 ref。
    pub async fn create_branch(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        repo_id: &RepoId,
        name: &str,
        from_ref: &str,
    ) -> Result<RefRecord, ItemError> {
        Self::ensure_write(actor, school_id)?;
        if name.is_empty() || name == from_ref {
            return Err(ItemError::InvalidArgument);
        }
        let source = self
            .git
            .get_ref(school_id, repo_id, from_ref)
            .await?
            .ok_or(ItemError::NotFound)?;
        if self.git.get_ref(school_id, repo_id, name).await?.is_some() {
            return Err(ItemError::InvalidArgument);
        }
        let now = self.clock.now();
        let reference = RefRecord {
            school_id: school_id.clone(),
            repo_id: repo_id.clone(),
            name: name.to_owned(),
            target_hash: source.target_hash.clone(),
            is_branch: true,
            protected: false,
            updated_at: now,
        };
        self.git.set_ref(&reference, None).await?;
        self.git
            .append_reflog(&ReflogRecord {
                school_id: school_id.clone(),
                repo_id: repo_id.clone(),
                ref_name: name.to_owned(),
                old_hash: None,
                new_hash: source.target_hash,
                actor: actor.id.clone(),
                reason: format!("branch from {from_ref}"),
                created_at: now,
            })
            .await?;
        Ok(reference)
    }

    /// 附注标签：发布时指向某个 commit，组卷按 tag 精确复现。
    pub async fn tag(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        repo_id: &RepoId,
        name: &str,
        commit_hash: &ObjectHash,
    ) -> Result<RefRecord, ItemError> {
        Self::ensure_write(actor, school_id)?;
        if name.is_empty() {
            return Err(ItemError::InvalidArgument);
        }
        self.git
            .get_commit(school_id, commit_hash)
            .await?
            .ok_or(ItemError::NotFound)?;
        let now = self.clock.now();
        let reference = RefRecord {
            school_id: school_id.clone(),
            repo_id: repo_id.clone(),
            name: name.to_owned(),
            target_hash: commit_hash.clone(),
            is_branch: false,
            protected: true,
            updated_at: now,
        };
        self.git.set_ref(&reference, None).await?;
        Ok(reference)
    }

    /// 反向提交：不改写历史，生成一个内容取父版本的新 commit。
    pub async fn revert(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        repo_id: &RepoId,
        branch: &str,
        target_hash: &ObjectHash,
    ) -> Result<CommitRecord, ItemError> {
        Self::ensure_write(actor, school_id)?;
        let reference = self
            .git
            .get_ref(school_id, repo_id, branch)
            .await?
            .ok_or(ItemError::NotFound)?;
        if reference.protected || !reference.is_branch {
            return Err(ItemError::BranchProtected);
        }
        let target = self
            .git
            .get_commit(school_id, target_hash)
            .await?
            .ok_or(ItemError::NotFound)?;
        let parent_hash = target
            .parent_hashes
            .first()
            .ok_or(ItemError::InvalidArgument)?;
        let current = self
            .base_entries(school_id, Some(&reference.target_hash))
            .await?;
        let before = self.base_entries(school_id, Some(parent_hash)).await?;
        let after = self.base_entries(school_id, Some(target_hash)).await?;
        let entries = revert_entries(&current, &before, &after);
        let old = reference.target_hash.clone();
        self.write_commit(
            school_id,
            repo_id,
            branch,
            vec![old.clone()],
            entries,
            actor,
            &format!("revert {target_hash}"),
            Some(&old),
        )
        .await
    }

    async fn blob_value(
        &self,
        school_id: &SchoolId,
        hash: Option<&ObjectHash>,
    ) -> Result<Option<serde_json::Value>, ItemError> {
        let Some(hash) = hash else {
            return Ok(None);
        };
        Ok(self
            .git
            .get_blob(school_id, hash)
            .await?
            .map(|blob| blob.content))
    }

    async fn compute_merge(
        &self,
        school_id: &SchoolId,
        mr_id: &MrId,
        base_entries: &BTreeMap<StableId, ObjectHash>,
        ours_entries: &BTreeMap<StableId, ObjectHash>,
        theirs_entries: &BTreeMap<StableId, ObjectHash>,
    ) -> Result<MergeComputation, ItemError> {
        let paths: BTreeSet<StableId> = base_entries
            .keys()
            .chain(ours_entries.keys())
            .chain(theirs_entries.keys())
            .cloned()
            .collect();
        let mut entries = BTreeMap::new();
        let mut conflicts = Vec::new();
        let mut outcomes = BTreeMap::new();
        for path in paths.iter() {
            let base = self.blob_value(school_id, base_entries.get(path)).await?;
            let ours = self.blob_value(school_id, ours_entries.get(path)).await?;
            let theirs = self.blob_value(school_id, theirs_entries.get(path)).await?;
            let null = serde_json::Value::Null;
            let outcome = merge3(
                base.as_ref().unwrap_or(&null),
                ours.as_ref().unwrap_or(&null),
                theirs.as_ref().unwrap_or(&null),
                &MergeOptions::default(),
            );
            if outcome.is_clean() {
                if let Some(value) = &outcome.value {
                    let hash = content_hash(value);
                    self.git
                        .put_blob(&BlobRecord {
                            hash: hash.clone(),
                            school_id: school_id.clone(),
                            kind: BlobKind::Item,
                            content: value.clone(),
                            created_at: self.clock.now(),
                        })
                        .await?;
                    entries.insert(path.clone(), hash);
                }
            } else {
                for conflict in &outcome.conflicts {
                    conflicts.push(MergeConflict {
                        mr_id: mr_id.clone(),
                        stable_id: path.clone(),
                        pointer: conflict.pointer.clone(),
                        base_value: Some(conflict.base_value.clone()),
                        ours_value: Some(conflict.ours_value.clone()),
                        theirs_value: Some(conflict.theirs_value.clone()),
                        resolution: None,
                        resolved: false,
                    });
                }
                outcomes.insert(path.clone(), outcome);
                if let Some(hash) = ours_entries.get(path) {
                    entries.insert(path.clone(), hash.clone());
                }
            }
        }
        Ok(MergeComputation {
            entries,
            conflicts,
            outcomes,
        })
    }

    /// 发起 MR：记录 merge-base，逐字段合并；有冲突则显式落库等待人工决议。
    pub async fn open_merge_request(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        repo_id: &RepoId,
        source_ref: &str,
        target_ref: &str,
    ) -> Result<MergeRequest, ItemError> {
        Self::ensure_write(actor, school_id)?;
        let source = self
            .git
            .get_ref(school_id, repo_id, source_ref)
            .await?
            .ok_or(ItemError::NotFound)?;
        let target = self
            .git
            .get_ref(school_id, repo_id, target_ref)
            .await?
            .ok_or(ItemError::NotFound)?;
        let source_commit = self
            .git
            .get_commit(school_id, &source.target_hash)
            .await?
            .ok_or(ItemError::NotFound)?;
        let target_commit = self
            .git
            .get_commit(school_id, &target.target_hash)
            .await?
            .ok_or(ItemError::NotFound)?;
        let graph = self
            .git
            .ancestors(
                school_id,
                repo_id,
                &[source_commit.hash.clone(), target_commit.hash.clone()],
            )
            .await?;
        let base_hash = merge_base(&graph, &source_commit.hash, &target_commit.hash)
            .ok_or(ItemError::InvalidArgument)?;
        let base_entries = self.base_entries(school_id, Some(&base_hash)).await?;
        let ours_entries = self
            .base_entries(school_id, Some(&target_commit.hash))
            .await?;
        let theirs_entries = self
            .base_entries(school_id, Some(&source_commit.hash))
            .await?;

        let mr_id = self.ids.new_id();
        let computation = self
            .compute_merge(
                school_id,
                &mr_id,
                &base_entries,
                &ours_entries,
                &theirs_entries,
            )
            .await?;
        let mr = MergeRequest {
            mr_id: mr_id.clone(),
            school_id: school_id.clone(),
            repo_id: repo_id.clone(),
            source_ref: source_ref.to_owned(),
            target_ref: target_ref.to_owned(),
            status: if computation.conflicts.is_empty() {
                MrStatus::Open
            } else {
                MrStatus::Conflict
            },
            base_hash: Some(base_hash),
            author: actor.id.clone(),
            reviewer: None,
            created_at: self.clock.now(),
        };
        self.mr_store.create_mr(&mr).await?;
        if !computation.conflicts.is_empty() {
            self.mr_store.put_conflicts(&computation.conflicts).await?;
        }
        Ok(mr)
    }

    /// 执行合并。resolutions 按题目 → JSON Pointer 给出人工决议；未解决的冲突一律拒绝。
    pub async fn merge_mr(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        mr_id: &MrId,
        resolutions: &BTreeMap<StableId, BTreeMap<String, serde_json::Value>>,
    ) -> Result<CommitRecord, ItemError> {
        Self::ensure_write(actor, school_id)?;
        let mut mr = self
            .mr_store
            .get_mr(school_id, mr_id)
            .await?
            .ok_or(ItemError::NotFound)?;
        if matches!(mr.status, MrStatus::Merged | MrStatus::Closed) {
            return Err(ItemError::InvalidArgument);
        }
        let source = self
            .git
            .get_ref(school_id, &mr.repo_id, &mr.source_ref)
            .await?
            .ok_or(ItemError::NotFound)?;
        let target = self
            .git
            .get_ref(school_id, &mr.repo_id, &mr.target_ref)
            .await?
            .ok_or(ItemError::NotFound)?;
        let base_hash = mr.base_hash.clone().ok_or(ItemError::InvalidArgument)?;
        let base_entries = self.base_entries(school_id, Some(&base_hash)).await?;
        let ours_entries = self
            .base_entries(school_id, Some(&target.target_hash))
            .await?;
        let theirs_entries = self
            .base_entries(school_id, Some(&source.target_hash))
            .await?;
        let mut computation = self
            .compute_merge(
                school_id,
                mr_id,
                &base_entries,
                &ours_entries,
                &theirs_entries,
            )
            .await?;

        for (stable_id, outcome) in &computation.outcomes {
            let Some(item_resolutions) = resolutions.get(stable_id) else {
                return Err(ItemError::ConflictUnresolved);
            };
            let Some(value) = resolve(outcome, item_resolutions) else {
                return Err(ItemError::ConflictUnresolved);
            };
            let hash = content_hash(&value);
            self.git
                .put_blob(&BlobRecord {
                    hash: hash.clone(),
                    school_id: school_id.clone(),
                    kind: BlobKind::Item,
                    content: value,
                    created_at: self.clock.now(),
                })
                .await?;
            computation.entries.insert(stable_id.clone(), hash);
        }
        if !computation.conflicts.is_empty() {
            let mut resolved = computation.conflicts.clone();
            for conflict in &mut resolved {
                if let Some(value) = resolutions
                    .get(&conflict.stable_id)
                    .and_then(|map| map.get(&conflict.pointer))
                {
                    conflict.resolution = Some(value.clone());
                    conflict.resolved = true;
                }
            }
            self.mr_store.put_conflicts(&resolved).await?;
        }

        let old = target.target_hash.clone();
        let commit = self
            .write_commit(
                school_id,
                &mr.repo_id,
                &mr.target_ref,
                vec![old.clone(), source.target_hash.clone()],
                computation.entries,
                actor,
                &format!("merge {} into {}", mr.source_ref, mr.target_ref),
                Some(&old),
            )
            .await?;
        mr.status = MrStatus::Merged;
        mr.reviewer = Some(actor.id.clone());
        self.mr_store.update_mr(&mr).await?;
        Ok(commit)
    }
}
