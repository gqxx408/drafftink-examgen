//! 用内存适配器验证编排层：提交、分支、三方合并、冲突决议与回溯。
//! 这些测试不连数据库，覆盖的是 core 的编排语义与 domain 算法的接线。

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use drafftink_contracts::{AccessClaims, Actor, ActorRole, Scope};
use item_core::ItemService;
use item_domain::compute_tree_hash;
use item_ports::{
    BlobRecord, Clock, CommitRecord, GitStore, IdGenerator, ItemContent, ItemError, ItemRecord,
    MergeConflict, MergeRequest, MrStore, ObjectHash, RefRecord, ReflogRecord, Repo, RepoId,
    RepoStore, SchoolId, StableId, TreeRecord,
};

type BlobKey = (String, String);
type RefKey = (String, String, String);
type ItemKey = (String, String, String);

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap()
}

fn actor() -> Actor {
    Actor::new("teacher-1", ActorRole::Teacher, Scope::new("school-1"))
}

#[derive(Default)]
struct MemoryState {
    repos: HashMap<String, Repo>,
    items: HashMap<ItemKey, ItemRecord>,
    blobs: HashMap<BlobKey, BlobRecord>,
    trees: HashMap<BlobKey, TreeRecord>,
    commits: HashMap<BlobKey, CommitRecord>,
    refs: HashMap<RefKey, RefRecord>,
    reflogs: Vec<ReflogRecord>,
    mrs: HashMap<String, MergeRequest>,
    conflicts: HashMap<String, Vec<MergeConflict>>,
}

#[derive(Default)]
struct MemoryStore {
    state: Mutex<MemoryState>,
}

#[async_trait]
impl RepoStore for MemoryStore {
    async fn create_repo(&self, repo: &Repo) -> Result<(), ItemError> {
        self.state
            .lock()
            .unwrap()
            .repos
            .insert(repo.repo_id.clone(), repo.clone());
        Ok(())
    }

    async fn get_repo(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
    ) -> Result<Option<Repo>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .repos
            .get(repo_id)
            .filter(|repo| repo.school_id == *school_id)
            .cloned())
    }

    async fn list_repos(&self, school_id: &SchoolId) -> Result<Vec<Repo>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .repos
            .values()
            .filter(|repo| repo.school_id == *school_id)
            .cloned()
            .collect())
    }

    async fn write_item(&self, item: &ItemRecord) -> Result<(), ItemError> {
        self.state.lock().unwrap().items.insert(
            (
                item.school_id.clone(),
                item.repo_id.clone(),
                item.stable_id.clone(),
            ),
            item.clone(),
        );
        Ok(())
    }

    async fn get_item(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        stable_id: &StableId,
    ) -> Result<Option<ItemRecord>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .items
            .get(&(school_id.clone(), repo_id.clone(), stable_id.clone()))
            .cloned())
    }
}

#[async_trait]
impl GitStore for MemoryStore {
    async fn put_blob(&self, blob: &BlobRecord) -> Result<(), ItemError> {
        self.state
            .lock()
            .unwrap()
            .blobs
            .insert((blob.school_id.clone(), blob.hash.clone()), blob.clone());
        Ok(())
    }

    async fn get_blob(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<BlobRecord>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .blobs
            .get(&(school_id.clone(), hash.clone()))
            .cloned())
    }

    async fn put_tree(&self, tree: &TreeRecord) -> Result<(), ItemError> {
        self.state
            .lock()
            .unwrap()
            .trees
            .insert((tree.school_id.clone(), tree.hash.clone()), tree.clone());
        Ok(())
    }

    async fn get_tree(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<TreeRecord>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .trees
            .get(&(school_id.clone(), hash.clone()))
            .cloned())
    }

    async fn put_commit(&self, commit: &CommitRecord) -> Result<(), ItemError> {
        self.state.lock().unwrap().commits.insert(
            (commit.school_id.clone(), commit.hash.clone()),
            commit.clone(),
        );
        Ok(())
    }

    async fn get_commit(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<CommitRecord>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .commits
            .get(&(school_id.clone(), hash.clone()))
            .cloned())
    }

    async fn get_ref(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        name: &str,
    ) -> Result<Option<RefRecord>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .refs
            .get(&(school_id.clone(), repo_id.clone(), name.to_owned()))
            .cloned())
    }

    async fn set_ref(
        &self,
        reference: &RefRecord,
        expected_old: Option<&ObjectHash>,
    ) -> Result<(), ItemError> {
        let mut state = self.state.lock().unwrap();
        let key = (
            reference.school_id.clone(),
            reference.repo_id.clone(),
            reference.name.clone(),
        );
        let current = state
            .refs
            .get(&key)
            .map(|reference| reference.target_hash.clone());
        if current.as_ref() != expected_old {
            return Err(ItemError::ConflictUnresolved);
        }
        state.refs.insert(key, reference.clone());
        Ok(())
    }

    async fn append_reflog(&self, entry: &ReflogRecord) -> Result<(), ItemError> {
        self.state.lock().unwrap().reflogs.push(entry.clone());
        Ok(())
    }

    async fn list_commits(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        limit: usize,
    ) -> Result<Vec<CommitRecord>, ItemError> {
        let state = self.state.lock().unwrap();
        let mut commits: Vec<CommitRecord> = state
            .commits
            .values()
            .filter(|commit| commit.school_id == *school_id && commit.repo_id == *repo_id)
            .cloned()
            .collect();
        commits.sort_by_key(|commit| commit.hash.clone());
        commits.truncate(limit);
        Ok(commits)
    }

    async fn ancestors(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        heads: &[ObjectHash],
    ) -> Result<HashMap<ObjectHash, Vec<ObjectHash>>, ItemError> {
        let state = self.state.lock().unwrap();
        let mut graph = HashMap::new();
        let mut queue: Vec<ObjectHash> = heads.to_vec();
        while let Some(hash) = queue.pop() {
            let Some(commit) = state.commits.get(&(school_id.clone(), hash.clone())) else {
                continue;
            };
            if commit.school_id != *school_id || commit.repo_id != *repo_id {
                continue;
            }
            if graph.insert(hash, commit.parent_hashes.clone()).is_none() {
                queue.extend(commit.parent_hashes.iter().cloned());
            }
        }
        Ok(graph)
    }
}

#[async_trait]
impl MrStore for MemoryStore {
    async fn create_mr(&self, mr: &MergeRequest) -> Result<(), ItemError> {
        self.state
            .lock()
            .unwrap()
            .mrs
            .insert(mr.mr_id.clone(), mr.clone());
        Ok(())
    }

    async fn get_mr(
        &self,
        school_id: &SchoolId,
        mr_id: &str,
    ) -> Result<Option<MergeRequest>, ItemError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .mrs
            .get(mr_id)
            .filter(|mr| mr.school_id == *school_id)
            .cloned())
    }

    async fn update_mr(&self, mr: &MergeRequest) -> Result<(), ItemError> {
        self.state
            .lock()
            .unwrap()
            .mrs
            .insert(mr.mr_id.clone(), mr.clone());
        Ok(())
    }

    async fn put_conflicts(&self, conflicts: &[MergeConflict]) -> Result<(), ItemError> {
        let mut state = self.state.lock().unwrap();
        for conflict in conflicts {
            let entry = state.conflicts.entry(conflict.mr_id.clone()).or_default();
            if let Some(existing) = entry.iter_mut().find(|item| {
                item.stable_id == conflict.stable_id && item.pointer == conflict.pointer
            }) {
                *existing = conflict.clone();
            } else {
                entry.push(conflict.clone());
            }
        }
        Ok(())
    }

    async fn list_conflicts(
        &self,
        school_id: &SchoolId,
        mr_id: &str,
    ) -> Result<Vec<MergeConflict>, ItemError> {
        let state = self.state.lock().unwrap();
        let allowed = state
            .mrs
            .get(mr_id)
            .is_some_and(|mr| mr.school_id == *school_id);
        if !allowed {
            return Ok(Vec::new());
        }
        Ok(state.conflicts.get(mr_id).cloned().unwrap_or_default())
    }
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        fixed_now()
    }
}

struct CountingIds(AtomicU64);
impl IdGenerator for CountingIds {
    fn new_id(&self) -> String {
        format!("id-{}", self.0.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

type Service = ItemService<MemoryStore, MemoryStore, MemoryStore, FixedClock, CountingIds>;

async fn seed(protected_main: bool) -> (Arc<MemoryStore>, Service) {
    let store = Arc::new(MemoryStore::default());
    let clock = Arc::new(FixedClock);
    let ids = Arc::new(CountingIds(AtomicU64::new(0)));
    let service = ItemService::new(store.clone(), store.clone(), store.clone(), clock, ids);

    let empty_entries = BTreeMap::new();
    let tree_hash = compute_tree_hash(&empty_entries);
    let hash = item_domain::compute_commit_hash(&tree_hash, &[], "system", "init", fixed_now());
    store
        .put_tree(&TreeRecord {
            hash: tree_hash,
            school_id: "school-1".to_owned(),
            entries: empty_entries,
            created_at: fixed_now(),
        })
        .await
        .unwrap();
    store
        .put_commit(&CommitRecord {
            hash: hash.clone(),
            school_id: "school-1".to_owned(),
            repo_id: "math-g7".to_owned(),
            tree_hash: compute_tree_hash(&BTreeMap::new()),
            parent_hashes: Vec::new(),
            author: "system".to_owned(),
            message: "init".to_owned(),
            created_at: fixed_now(),
        })
        .await
        .unwrap();
    store
        .create_repo(&Repo {
            repo_id: "math-g7".to_owned(),
            school_id: "school-1".to_owned(),
            name: "七年级数学".to_owned(),
            default_branch: "main".to_owned(),
        })
        .await
        .unwrap();
    store
        .set_ref(
            &RefRecord {
                school_id: "school-1".to_owned(),
                repo_id: "math-g7".to_owned(),
                name: "main".to_owned(),
                target_hash: hash,
                is_branch: true,
                protected: protected_main,
                updated_at: fixed_now(),
            },
            None,
        )
        .await
        .unwrap();
    (store, service)
}

fn content(stem: &str) -> ItemContent {
    ItemContent {
        stem: stem.to_owned(),
        answer: "A".to_owned(),
        score: 5,
        ..ItemContent::default()
    }
}

async fn tree_entries(store: &MemoryStore, commit: &CommitRecord) -> BTreeMap<String, String> {
    store
        .get_tree(&commit.school_id, &commit.tree_hash)
        .await
        .unwrap()
        .unwrap()
        .entries
}

async fn stem_of(store: &MemoryStore, commit: &CommitRecord, stable_id: &str) -> String {
    let entries = tree_entries(store, commit).await;
    let hash = entries.get(stable_id).unwrap();
    store
        .get_blob(&commit.school_id, hash)
        .await
        .unwrap()
        .unwrap()
        .content["stem"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn commit_writes_objects_ref_and_reflog() {
    let (store, service) = seed(false).await;
    service
        .create_branch(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "main",
        )
        .await
        .unwrap();

    let commit = service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "新增题目",
            &[("i1".to_owned(), Some(content("原题")))],
        )
        .await
        .unwrap();

    assert_eq!(commit.parent_hashes.len(), 1);
    assert_eq!(commit.message, "新增题目");
    assert_eq!(stem_of(&store, &commit, "i1").await, "原题");
    let reference = store
        .get_ref(&"school-1".to_owned(), &"math-g7".to_owned(), "teacher/zs")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reference.target_hash, commit.hash);
    assert!(store.state.lock().unwrap().reflogs.len() >= 2);
    assert!(store
        .get_item(
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            &"i1".to_owned()
        )
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn protected_branch_rejects_direct_commit() {
    let (_, service) = seed(true).await;
    let err = service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "main",
            "直推",
            &[("i1".to_owned(), Some(content("x")))],
        )
        .await
        .unwrap_err();
    assert_eq!(err, ItemError::BranchProtected);
}

#[tokio::test]
async fn merge_request_without_conflict_creates_merge_commit() {
    let (store, service) = seed(true).await;
    service
        .create_branch(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "main",
        )
        .await
        .unwrap();
    service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "改题",
            &[("i1".to_owned(), Some(content("新版")))],
        )
        .await
        .unwrap();

    let mr = service
        .open_merge_request(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "main",
        )
        .await
        .unwrap();
    assert_eq!(mr.status, item_ports::MrStatus::Open);

    let merged = service
        .merge_mr(
            &actor(),
            &"school-1".to_owned(),
            &mr.mr_id,
            &BTreeMap::new(),
        )
        .await
        .unwrap();
    assert_eq!(merged.parent_hashes.len(), 2);
    assert_eq!(stem_of(&store, &merged, "i1").await, "新版");
    let main = store
        .get_ref(&"school-1".to_owned(), &"math-g7".to_owned(), "main")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(main.target_hash, merged.hash);
    assert!(main.protected, "合并后仍保持受保护标记");
}

#[tokio::test]
async fn same_field_conflict_requires_explicit_resolution() {
    let (store, service) = seed(false).await;
    service
        .create_branch(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "main",
        )
        .await
        .unwrap();
    service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "main",
            "主干改题",
            &[("i1".to_owned(), Some(content("主干版")))],
        )
        .await
        .unwrap();
    service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "个人改题",
            &[("i1".to_owned(), Some(content("个人版")))],
        )
        .await
        .unwrap();

    let mr = service
        .open_merge_request(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "teacher/zs",
            "main",
        )
        .await
        .unwrap();
    assert_eq!(mr.status, item_ports::MrStatus::Conflict);
    let conflicts = store
        .state
        .lock()
        .unwrap()
        .conflicts
        .get(&mr.mr_id)
        .unwrap()
        .clone();
    assert_eq!(conflicts[0].pointer, "/stem");

    assert_eq!(
        service
            .merge_mr(
                &actor(),
                &"school-1".to_owned(),
                &mr.mr_id,
                &BTreeMap::new()
            )
            .await
            .unwrap_err(),
        ItemError::ConflictUnresolved
    );

    let resolutions = BTreeMap::from([(
        "i1".to_owned(),
        BTreeMap::from([("/stem".to_owned(), serde_json::json!("教研定稿"))]),
    )]);
    let merged = service
        .merge_mr(&actor(), &"school-1".to_owned(), &mr.mr_id, &resolutions)
        .await
        .unwrap();
    assert_eq!(stem_of(&store, &merged, "i1").await, "教研定稿");
}

#[tokio::test]
async fn revert_restores_parent_version() {
    let (store, service) = seed(false).await;
    let first = service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "main",
            "v1",
            &[("i1".to_owned(), Some(content("v1")))],
        )
        .await
        .unwrap();
    let second = service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "main",
            "v2",
            &[("i1".to_owned(), Some(content("v2")))],
        )
        .await
        .unwrap();

    let reverted = service
        .revert(
            &actor(),
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "main",
            &second.hash,
        )
        .await
        .unwrap();
    assert_eq!(stem_of(&store, &reverted, "i1").await, "v1");
    assert_ne!(
        reverted.hash, first.hash,
        "revert 生成新 commit 而非改写历史"
    );
}

#[tokio::test]
async fn claims_from_different_school_are_denied() {
    let now = fixed_now();
    let claims = AccessClaims {
        sub: "teacher-1".to_owned(),
        aud: "sharing".to_owned(),
        iss: "drafftink-id".to_owned(),
        exp: (now + chrono::Duration::minutes(10)).timestamp(),
        iat: now.timestamp(),
        role: ActorRole::Teacher,
        scope: Scope::new("school-2"),
    };
    let outsider = claims
        .validate_at(now, Some("sharing"), Some("drafftink-id"))
        .unwrap();
    let (_, service) = seed(false).await;
    let err = service
        .commit(
            &outsider,
            &"school-1".to_owned(),
            &"math-g7".to_owned(),
            "main",
            "越权",
            &[("i1".to_owned(), Some(content("x")))],
        )
        .await
        .unwrap_err();
    assert_eq!(err, ItemError::ScopeDenied);
}

#[tokio::test]
async fn item_ingest_roundtrip_single_and_batch() {
    use item_ports::GitStore;

    let (store, service) = seed(false).await;
    let school = "school-1".to_owned();
    let repo = "math-g7".to_owned();

    // 单题录题：由 core 生成 stable_id，写完可用 get_item + get_blob 读回完整内容。
    let id = service.new_stable_id();
    assert!(!id.is_empty());
    let item = ItemContent {
        stem: "方程 x^2-5x+6=0 的两根之和为".to_owned(),
        answer: "5".to_owned(),
        analysis: "由韦达定理 x1+x2=5".to_owned(),
        score: 3,
        ..content("stem")
    };
    let commit = service
        .commit(
            &actor(),
            &school,
            &repo,
            "main",
            "录题",
            &[(id.clone(), Some(item.clone()))],
        )
        .await
        .unwrap();
    let record = store.get_item(&school, &repo, &id).await.unwrap().unwrap();
    let blob = store.get_blob(&school, &record.current_blob).await.unwrap().unwrap();
    let restored: ItemContent = serde_json::from_value(blob.content).unwrap();
    assert_eq!(restored, item, "详情读取应还原选项/答案/解析完整内容");
    assert_eq!(
        record.current_blob,
        item_domain::content_hash(&item.to_value()),
        "blob 哈希必须是 Canonical JSON 的 SHA-256"
    );

    // 批量录题：一次 commit 写入多题，逐题可回读且共享同一 commit。
    let a = service.new_stable_id();
    let b = service.new_stable_id();
    assert_ne!(a, b);
    let batch = service
        .commit(
            &actor(),
            &school,
            &repo,
            "main",
            "批量录题",
            &[
                (a.clone(), Some(content("第一题"))),
                (b.clone(), Some(content("第二题"))),
            ],
        )
        .await
        .unwrap();
    assert_ne!(batch.hash, commit.hash);
    assert_eq!(stem_of(&store, &batch, &a).await, "第一题");
    assert_eq!(stem_of(&store, &batch, &b).await, "第二题");
}

#[tokio::test]
async fn create_repo_initializes_default_branch_for_immediate_ingest() {
    use item_ports::{GitStore, Repo};

    let store = Arc::new(MemoryStore::default());
    let service = ItemService::new(
        store.clone(),
        store.clone(),
        store.clone(),
        Arc::new(FixedClock),
        Arc::new(CountingIds(AtomicU64::new(0))),
    );
    service
        .create_repo(
            &actor(),
            &Repo {
                repo_id: "fresh-bank".to_owned(),
                school_id: "school-1".to_owned(),
                name: "新库".to_owned(),
                default_branch: "main".to_owned(),
            },
        )
        .await
        .unwrap();
    assert!(store
        .get_ref(&"school-1".to_owned(), &"fresh-bank".to_owned(), "main")
        .await
        .unwrap()
        .is_some());
    let commit = service
        .commit(
            &actor(),
            &"school-1".to_owned(),
            &"fresh-bank".to_owned(),
            "main",
            "直接录题",
            &[("i1".to_owned(), Some(content("新库第一题")))],
        )
        .await
        .unwrap();
    assert_eq!(stem_of(&store, &commit, "i1").await, "新库第一题");
}
