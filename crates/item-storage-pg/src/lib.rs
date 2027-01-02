//! # item-storage-pg
//!
//! PostgreSQL 适配器。所有 SQL 都显式带 school_id；写 ref 用事务 + FOR UPDATE CAS。
//! 查询用运行时 SQL（非编译期宏），因此无需在构建机上连接数据库。

use std::collections::{BTreeMap, HashMap};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use drafftink_contracts::{Actor, EventEnvelope, EventPayload, FormulaAsset};
use item_ports::{
    AuditRecord, AuditStore, BlobKind, BlobRecord, CandidateItem, CandidateSource, CommitRecord,
    FormulaAssetRecord, GitStore, IdGenerator, ItemContent, ItemError, ItemQuery, ItemRecord,
    KnowledgeNode, KnowledgeTreeStore, L3SecretRecord, L3SecretStore, MergeConflict, MergeRequest,
    MrStatus, MrStore, ObjectHash, OutboxEvent, Page, RefRecord, ReflogRecord, Repo, RepoId,
    RepoStore, ReviewDecision, ReviewStore, SchoolId, SearchFilter, SearchHit, StableId,
    PaperTask, PaperTaskStatus, TreeRecord,
};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use tracing::warn;

pub struct PgStore {
    pool: PgPool,
}

fn storage_error() -> ItemError {
    // 不打印 sqlx 错误详情：其中可能含连接串或凭据。
    warn!("数据库操作失败");
    ItemError::Storage
}

impl PgStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn connect(url: &str) -> Result<Self, ItemError> {
        let pool = sqlx::PgPool::connect(url)
            .await
            .map_err(|_| storage_error())?;
        Ok(Self::new(pool))
    }

    /// 延迟连接：服务可先启动并暴露 /health，数据库故障在请求时以 E_ITEM_STORAGE 暴露。
    pub fn connect_lazy(url: &str) -> Result<Self, ItemError> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy(url)
            .map_err(|_| storage_error())?;
        Ok(Self::new(pool))
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

fn blob_kind(kind: BlobKind) -> &'static str {
    match kind {
        BlobKind::Item => "item",
        BlobKind::FormulaAsset => "formula_asset",
    }
}

fn parse_blob_kind(kind: &str) -> Result<BlobKind, ItemError> {
    match kind {
        "item" => Ok(BlobKind::Item),
        "formula_asset" => Ok(BlobKind::FormulaAsset),
        _ => Err(storage_error()),
    }
}

fn mr_status(status: &str) -> Result<MrStatus, ItemError> {
    match status {
        "open" => Ok(MrStatus::Open),
        "conflict" => Ok(MrStatus::Conflict),
        "merged" => Ok(MrStatus::Merged),
        "closed" => Ok(MrStatus::Closed),
        _ => Err(storage_error()),
    }
}

fn status_str(status: MrStatus) -> &'static str {
    match status {
        MrStatus::Open => "open",
        MrStatus::Conflict => "conflict",
        MrStatus::Merged => "merged",
        MrStatus::Closed => "closed",
    }
}

#[derive(FromRow)]
struct RepoRow {
    id: String,
    school_id: String,
    name: String,
    default_branch: String,
}

#[derive(FromRow)]
struct ItemRow {
    stable_id: String,
    repo_id: String,
    school_id: String,
    current_blob: String,
}

#[derive(FromRow)]
struct BlobRow {
    hash: String,
    school_id: String,
    kind: String,
    content: Value,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct TreeRow {
    hash: String,
    school_id: String,
    entries: Value,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct CommitRow {
    hash: String,
    school_id: String,
    repo_id: String,
    tree_hash: String,
    parent_hashes: Vec<String>,
    author: String,
    message: String,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct RefRow {
    school_id: String,
    repo_id: String,
    name: String,
    target_hash: String,
    is_branch: bool,
    protected: bool,
    updated_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct AncestorRow {
    hash: String,
    parents: Vec<String>,
}

#[derive(FromRow)]
struct MrRow {
    mr_id: String,
    school_id: String,
    repo_id: String,
    source_ref: String,
    target_ref: String,
    status: String,
    base_hash: Option<String>,
    author: String,
    reviewer: Option<String>,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct ConflictRow {
    mr_id: String,
    stable_id: String,
    json_pointer: String,
    base_value: Option<Value>,
    ours_value: Option<Value>,
    theirs_value: Option<Value>,
    resolution: Option<Value>,
    resolved: bool,
}

#[derive(FromRow)]
struct CandidateRow {
    stable_id: String,
    blob_hash: String,
    content: Value,
    used_count: i32,
    minutes: i32,
    correct_rate: f64,
    discrimination: f64,
}

#[derive(FromRow)]
struct SearchRow {
    stable_id: String,
    blob_hash: String,
    content: Value,
    total: i64,
}

#[derive(FromRow)]
struct PaperRow {
    paper_id: String,
    school_id: String,
    repo_id: String,
    commit_hash: String,
    ref_name: String,
    sid: String,
    seed: i64,
    doc_hash: String,
    object_key: String,
    blueprint: Value,
    plan: Value,
    questions: Value,
    created_by: String,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct AuditRow {
    jti: String,
    school_id: String,
    paper_id: String,
    actor: String,
    audience: String,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
}

#[derive(FromRow)]
struct OutboxRow {
    seq: i64,
    event_id: String,
    schema_version: i32,
    occurred_at: DateTime<Utc>,
    actor: Value,
    payload: Value,
    depends_on: Vec<String>,
    acked_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct FormulaAssetRow {
    school_id: String,
    asset_id: String,
    content_hash: String,
    latex: String,
    svg_ref: String,
    source_mistake_id: String,
    reviewed_by: String,
    reviewed_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct L3Row {
    school_id: String,
    stable_id: String,
    key_id: String,
    ciphertext: Vec<u8>,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct SecurityAuditRow {
    audit_id: String,
    school_id: String,
    actor: String,
    action: String,
    subject: String,
    payload_hash: String,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct ReviewRow {
    operation_id: String,
    school_id: String,
    reviewer: String,
    approved: bool,
    reason: String,
    created_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct KnowledgeNodeRow {
    school_id: String,
    node_id: String,
    parent_id: Option<String>,
    label: String,
    path: String,
    textbook_tag: Option<String>,
    sort_order: i32,
}

#[async_trait]
impl RepoStore for PgStore {
    async fn create_repo(&self, repo: &Repo) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO repo(id, school_id, name, default_branch) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(&repo.repo_id)
        .bind(&repo.school_id)
        .bind(&repo.name)
        .bind(&repo.default_branch)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_repo(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
    ) -> Result<Option<Repo>, ItemError> {
        let row: Option<RepoRow> = sqlx::query_as(
            "SELECT id, school_id, name, default_branch FROM repo WHERE school_id = $1 AND id = $2",
        )
        .bind(school_id)
        .bind(repo_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.map(|row| Repo {
            repo_id: row.id,
            school_id: row.school_id,
            name: row.name,
            default_branch: row.default_branch,
        }))
    }

    async fn list_repos(&self, school_id: &SchoolId) -> Result<Vec<Repo>, ItemError> {
        let rows: Vec<RepoRow> = sqlx::query_as(
            "SELECT id, school_id, name, default_branch FROM repo WHERE school_id = $1 ORDER BY name",
        )
        .bind(school_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| Repo {
                repo_id: row.id,
                school_id: row.school_id,
                name: row.name,
                default_branch: row.default_branch,
            })
            .collect())
    }

    async fn write_item(&self, item: &ItemRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO item(stable_id, school_id, repo_id, current_blob) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (stable_id) DO UPDATE SET current_blob = EXCLUDED.current_blob",
        )
        .bind(&item.stable_id)
        .bind(&item.school_id)
        .bind(&item.repo_id)
        .bind(&item.current_blob)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_item(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        stable_id: &StableId,
    ) -> Result<Option<ItemRecord>, ItemError> {
        let row: Option<ItemRow> = sqlx::query_as(
            "SELECT stable_id, repo_id, school_id, current_blob FROM item \
             WHERE school_id = $1 AND repo_id = $2 AND stable_id = $3",
        )
        .bind(school_id)
        .bind(repo_id)
        .bind(stable_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.map(|row| ItemRecord {
            stable_id: row.stable_id,
            repo_id: row.repo_id,
            school_id: row.school_id,
            current_blob: row.current_blob,
        }))
    }
}

#[async_trait]
impl GitStore for PgStore {
    async fn put_blob(&self, blob: &BlobRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO git_blob(hash, school_id, kind, content, created_at) VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (hash) DO NOTHING",
        )
        .bind(&blob.hash)
        .bind(&blob.school_id)
        .bind(blob_kind(blob.kind))
        .bind(&blob.content)
        .bind(blob.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_blob(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<BlobRecord>, ItemError> {
        let row: Option<BlobRow> = sqlx::query_as(
            "SELECT hash, school_id, kind, content, created_at FROM git_blob WHERE school_id = $1 AND hash = $2",
        )
        .bind(school_id)
        .bind(hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        row.map(|row| {
            Ok(BlobRecord {
                hash: row.hash,
                school_id: row.school_id,
                kind: parse_blob_kind(&row.kind)?,
                content: row.content,
                created_at: row.created_at,
            })
        })
        .transpose()
    }

    async fn put_tree(&self, tree: &TreeRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO git_tree(hash, school_id, entries, created_at) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (hash) DO NOTHING",
        )
        .bind(&tree.hash)
        .bind(&tree.school_id)
        .bind(serde_json::to_value(&tree.entries).map_err(|_| storage_error())?)
        .bind(tree.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_tree(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<TreeRecord>, ItemError> {
        let row: Option<TreeRow> = sqlx::query_as(
            "SELECT hash, school_id, entries, created_at FROM git_tree WHERE school_id = $1 AND hash = $2",
        )
        .bind(school_id)
        .bind(hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        row.map(|row| {
            let entries: BTreeMap<StableId, ObjectHash> =
                serde_json::from_value(row.entries).map_err(|_| storage_error())?;
            Ok(TreeRecord {
                hash: row.hash,
                school_id: row.school_id,
                entries,
                created_at: row.created_at,
            })
        })
        .transpose()
    }

    async fn put_commit(&self, commit: &CommitRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO git_commit(hash, school_id, repo_id, tree_hash, parent_hashes, author, message, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (hash) DO NOTHING",
        )
        .bind(&commit.hash)
        .bind(&commit.school_id)
        .bind(&commit.repo_id)
        .bind(&commit.tree_hash)
        .bind(&commit.parent_hashes)
        .bind(&commit.author)
        .bind(&commit.message)
        .bind(commit.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_commit(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<CommitRecord>, ItemError> {
        let row: Option<CommitRow> = sqlx::query_as(
            "SELECT hash, school_id, repo_id, tree_hash, parent_hashes, author, message, created_at \
             FROM git_commit WHERE school_id = $1 AND hash = $2",
        )
        .bind(school_id)
        .bind(hash)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.map(|row| CommitRecord {
            hash: row.hash,
            school_id: row.school_id,
            repo_id: row.repo_id,
            tree_hash: row.tree_hash,
            parent_hashes: row.parent_hashes,
            author: row.author,
            message: row.message,
            created_at: row.created_at,
        }))
    }

    async fn get_ref(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        name: &str,
    ) -> Result<Option<RefRecord>, ItemError> {
        let row: Option<RefRow> = sqlx::query_as(
            "SELECT school_id, repo_id, name, target_hash, is_branch, protected, updated_at \
             FROM git_ref WHERE school_id = $1 AND repo_id = $2 AND name = $3",
        )
        .bind(school_id)
        .bind(repo_id)
        .bind(name)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.map(|row| RefRecord {
            school_id: row.school_id,
            repo_id: row.repo_id,
            name: row.name,
            target_hash: row.target_hash,
            is_branch: row.is_branch,
            protected: row.protected,
            updated_at: row.updated_at,
        }))
    }

    async fn set_ref(
        &self,
        reference: &RefRecord,
        expected_old: Option<&ObjectHash>,
    ) -> Result<(), ItemError> {
        let mut tx = self.pool.begin().await.map_err(|_| storage_error())?;
        let current: Option<String> = sqlx::query_scalar(
            "SELECT target_hash FROM git_ref WHERE school_id = $1 AND repo_id = $2 AND name = $3 FOR UPDATE",
        )
        .bind(&reference.school_id)
        .bind(&reference.repo_id)
        .bind(&reference.name)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| storage_error())?;
        if current.as_deref() != expected_old.map(String::as_str) {
            return Err(ItemError::ConflictUnresolved);
        }
        sqlx::query(
            "INSERT INTO git_ref(school_id, repo_id, name, target_hash, is_branch, protected, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (repo_id, name) DO UPDATE SET target_hash = EXCLUDED.target_hash, \
             is_branch = EXCLUDED.is_branch, protected = EXCLUDED.protected, updated_at = EXCLUDED.updated_at",
        )
        .bind(&reference.school_id)
        .bind(&reference.repo_id)
        .bind(&reference.name)
        .bind(&reference.target_hash)
        .bind(reference.is_branch)
        .bind(reference.protected)
        .bind(reference.updated_at)
        .execute(&mut *tx)
        .await
        .map_err(|_| storage_error())?;
        tx.commit().await.map_err(|_| storage_error())?;
        Ok(())
    }

    async fn append_reflog(&self, entry: &ReflogRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO git_reflog(school_id, repo_id, ref_name, old_hash, new_hash, actor, reason, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(&entry.school_id)
        .bind(&entry.repo_id)
        .bind(&entry.ref_name)
        .bind(&entry.old_hash)
        .bind(&entry.new_hash)
        .bind(&entry.actor)
        .bind(&entry.reason)
        .bind(entry.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn list_commits(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        limit: usize,
    ) -> Result<Vec<CommitRecord>, ItemError> {
        let rows: Vec<CommitRow> = sqlx::query_as(
            "SELECT hash, school_id, repo_id, tree_hash, parent_hashes, author, message, created_at \
             FROM git_commit WHERE school_id = $1 AND repo_id = $2 ORDER BY created_at DESC LIMIT $3",
        )
        .bind(school_id)
        .bind(repo_id)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| CommitRecord {
                hash: row.hash,
                school_id: row.school_id,
                repo_id: row.repo_id,
                tree_hash: row.tree_hash,
                parent_hashes: row.parent_hashes,
                author: row.author,
                message: row.message,
                created_at: row.created_at,
            })
            .collect())
    }

    async fn ancestors(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        heads: &[ObjectHash],
    ) -> Result<HashMap<ObjectHash, Vec<ObjectHash>>, ItemError> {
        let rows: Vec<AncestorRow> = sqlx::query_as(
            "WITH RECURSIVE reach(hash, parents) AS ( \
               SELECT hash, parent_hashes FROM git_commit \
               WHERE school_id = $1 AND repo_id = $2 AND hash = ANY($3) \
               UNION \
               SELECT c.hash, c.parent_hashes FROM git_commit c JOIN reach r ON c.hash = ANY(r.parents) \
               WHERE c.school_id = $1 AND c.repo_id = $2 \
             ) SELECT hash, parents FROM reach",
        )
        .bind(school_id)
        .bind(repo_id)
        .bind(heads)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| (row.hash, row.parents))
            .collect())
    }
}

#[async_trait]
impl MrStore for PgStore {
    async fn create_mr(&self, mr: &MergeRequest) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO merge_request(mr_id, school_id, repo_id, source_ref, target_ref, status, base_hash, author, reviewer, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) ON CONFLICT (mr_id) DO NOTHING",
        )
        .bind(&mr.mr_id)
        .bind(&mr.school_id)
        .bind(&mr.repo_id)
        .bind(&mr.source_ref)
        .bind(&mr.target_ref)
        .bind(status_str(mr.status))
        .bind(&mr.base_hash)
        .bind(&mr.author)
        .bind(&mr.reviewer)
        .bind(mr.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_mr(
        &self,
        school_id: &SchoolId,
        mr_id: &str,
    ) -> Result<Option<MergeRequest>, ItemError> {
        let row: Option<MrRow> = sqlx::query_as(
            "SELECT mr_id, school_id, repo_id, source_ref, target_ref, status, base_hash, author, reviewer, created_at \
             FROM merge_request WHERE school_id = $1 AND mr_id = $2",
        )
        .bind(school_id)
        .bind(mr_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        row.map(|row| {
            Ok(MergeRequest {
                mr_id: row.mr_id,
                school_id: row.school_id,
                repo_id: row.repo_id,
                source_ref: row.source_ref,
                target_ref: row.target_ref,
                status: mr_status(&row.status)?,
                base_hash: row.base_hash,
                author: row.author,
                reviewer: row.reviewer,
                created_at: row.created_at,
            })
        })
        .transpose()
    }

    async fn update_mr(&self, mr: &MergeRequest) -> Result<(), ItemError> {
        sqlx::query(
            "UPDATE merge_request SET status = $1, reviewer = $2 WHERE school_id = $3 AND mr_id = $4",
        )
        .bind(status_str(mr.status))
        .bind(&mr.reviewer)
        .bind(&mr.school_id)
        .bind(&mr.mr_id)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn put_conflicts(&self, conflicts: &[MergeConflict]) -> Result<(), ItemError> {
        let Some(first) = conflicts.first() else {
            return Ok(());
        };
        let school_id: String =
            sqlx::query_scalar("SELECT school_id FROM merge_request WHERE mr_id = $1")
                .bind(&first.mr_id)
                .fetch_one(&self.pool)
                .await
                .map_err(|_| storage_error())?;
        for conflict in conflicts {
            sqlx::query(
                "INSERT INTO merge_conflict(mr_id, school_id, stable_id, json_pointer, base_value, ours_value, theirs_value, resolution, resolved) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
                 ON CONFLICT (mr_id, stable_id, json_pointer) DO UPDATE SET \
                 resolution = EXCLUDED.resolution, resolved = EXCLUDED.resolved",
            )
            .bind(&conflict.mr_id)
            .bind(&school_id)
            .bind(&conflict.stable_id)
            .bind(&conflict.pointer)
            .bind(&conflict.base_value)
            .bind(&conflict.ours_value)
            .bind(&conflict.theirs_value)
            .bind(&conflict.resolution)
            .bind(conflict.resolved)
            .execute(&self.pool)
            .await
            .map_err(|_| storage_error())?;
        }
        Ok(())
    }

    async fn list_conflicts(
        &self,
        school_id: &SchoolId,
        mr_id: &str,
    ) -> Result<Vec<MergeConflict>, ItemError> {
        let rows: Vec<ConflictRow> = sqlx::query_as(
            "SELECT mr_id, stable_id, json_pointer, base_value, ours_value, theirs_value, resolution, resolved \
             FROM merge_conflict WHERE school_id = $1 AND mr_id = $2",
        )
        .bind(school_id)
        .bind(mr_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| MergeConflict {
                mr_id: row.mr_id,
                stable_id: row.stable_id,
                pointer: row.json_pointer,
                base_value: row.base_value,
                ours_value: row.ours_value,
                theirs_value: row.theirs_value,
                resolution: row.resolution,
                resolved: row.resolved,
            })
            .collect())
    }
}

#[async_trait]
impl CandidateSource for PgStore {
    async fn collect_candidates(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        ref_name: &str,
    ) -> Result<Vec<CandidateItem>, ItemError> {
        let rows: Vec<CandidateRow> = sqlx::query_as(
            "SELECT i.stable_id, b.hash AS blob_hash, b.content, \
                    COALESCE(s.used_count, 0) AS used_count, \
                    COALESCE(s.minutes, 5) AS minutes, \
                    COALESCE(s.correct_rate, 0) AS correct_rate, \
                    COALESCE(s.discrimination, 0) AS discrimination \
             FROM git_ref r \
             JOIN git_commit c ON c.hash = r.target_hash AND c.school_id = r.school_id \
             JOIN git_tree t ON t.hash = c.tree_hash AND t.school_id = r.school_id \
             JOIN LATERAL jsonb_each_text(t.entries) AS e(key, value) ON TRUE \
             JOIN item i ON i.stable_id = e.key AND i.repo_id = r.repo_id AND i.school_id = r.school_id \
             JOIN git_blob b ON b.hash = e.value AND b.school_id = r.school_id \
             LEFT JOIN item_stats s ON s.stable_id = i.stable_id AND s.school_id = i.school_id \
             WHERE r.school_id = $1 AND r.repo_id = $2 AND r.name = $3",
        )
        .bind(school_id)
        .bind(repo_id)
        .bind(ref_name)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;

        rows.into_iter()
            .map(|row| {
                let content: ItemContent =
                    serde_json::from_value(row.content).map_err(|_| storage_error())?;
                let quality_score = item_ports::dto::compute_quality_score(
                    row.correct_rate,
                    row.discrimination,
                    row.used_count,
                );
                Ok(CandidateItem {
                    stable_id: row.stable_id,
                    blob_hash: row.blob_hash,
                    content,
                    quality_score,
                    used_count: row.used_count.max(0) as u32,
                    minutes: row.minutes,
                })
            })
            .collect()
    }
}

#[async_trait]
impl ItemQuery for PgStore {
    async fn search(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        filter: &SearchFilter,
    ) -> Result<Page<SearchHit>, ItemError> {
        let tsquery = item_search::build_tsquery(&filter.keyword);
        let first_term = item_search::first_term(&filter.keyword);
        let knowledge_path = filter.knowledge_path.clone();
        let difficulty = filter
            .difficulty
            .and_then(|value| serde_json::to_value(value).ok())
            .and_then(|value| value.as_str().map(str::to_owned));
        let item_type = filter
            .item_type
            .and_then(|value| serde_json::to_value(value).ok())
            .and_then(|value| value.as_str().map(str::to_owned));
        let limit = filter.limit.clamp(1, 200) as i64;
        let offset = filter.offset as i64;

        let rows: Vec<SearchRow> = sqlx::query_as(
            "SELECT i.stable_id, b.hash AS blob_hash, b.content, COUNT(*) OVER() AS total \
             FROM item i \
             JOIN git_blob b ON b.hash = i.current_blob AND b.school_id = i.school_id \
             WHERE i.school_id = $1 AND i.repo_id = $2 \
               AND ($3::text IS NULL OR b.tsv @@ to_tsquery('simple', $3) \
                    OR position($4 IN b.content::text) > 0) \
               AND ($5::text IS NULL OR jsonb_exists(b.content->'knowledgePoints', $5)) \
               AND ($6::text IS NULL OR b.content->>'difficulty' = $6) \
               AND ($7::text IS NULL OR b.content->>'itemType' = $7) \
             ORDER BY i.stable_id LIMIT $8 OFFSET $9",
        )
        .bind(school_id)
        .bind(repo_id)
        .bind(tsquery)
        .bind(first_term)
        .bind(knowledge_path)
        .bind(difficulty)
        .bind(item_type)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;

        let total = rows.first().map(|row| row.total as usize).unwrap_or(0);
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let content: ItemContent =
                serde_json::from_value(row.content).map_err(|_| storage_error())?;
            items.push(SearchHit {
                stable_id: row.stable_id,
                blob_hash: row.blob_hash,
                stem: content.stem,
                knowledge_points: content.knowledge_points,
                difficulty: content.difficulty,
                item_type: content.item_type,
            });
        }
        Ok(Page {
            total,
            items,
            offset: filter.offset,
            limit: filter.limit.clamp(1, 200),
        })
    }
}

fn to_paper(row: PaperRow) -> Result<item_ports::PaperRecord, ItemError> {
    Ok(item_ports::PaperRecord {
        paper_id: row.paper_id,
        school_id: row.school_id,
        repo_id: row.repo_id,
        commit_hash: row.commit_hash,
        ref_name: row.ref_name,
        sid: row.sid,
        seed: row.seed as u64,
        doc_hash: row.doc_hash,
        object_key: row.object_key,
        blueprint: serde_json::from_value(row.blueprint).map_err(|_| storage_error())?,
        plan: serde_json::from_value(row.plan).map_err(|_| storage_error())?,
        questions: serde_json::from_value(row.questions).map_err(|_| storage_error())?,
        created_by: row.created_by,
        created_at: row.created_at,
    })
}

#[async_trait]
impl item_ports::PaperStore for PgStore {
    async fn create_paper(&self, paper: &item_ports::PaperRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO paper(paper_id, school_id, repo_id, commit_hash, ref_name, sid, seed, doc_hash, object_key, blueprint, plan, questions, created_by, created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) ON CONFLICT (paper_id) DO NOTHING",
        )
        .bind(&paper.paper_id)
        .bind(&paper.school_id)
        .bind(&paper.repo_id)
        .bind(&paper.commit_hash)
        .bind(&paper.ref_name)
        .bind(&paper.sid)
        .bind(paper.seed as i64)
        .bind(&paper.doc_hash)
        .bind(&paper.object_key)
        .bind(serde_json::to_value(&paper.blueprint).map_err(|_| storage_error())?)
        .bind(serde_json::to_value(&paper.plan).map_err(|_| storage_error())?)
        .bind(serde_json::to_value(&paper.questions).map_err(|_| storage_error())?)
        .bind(&paper.created_by)
        .bind(paper.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_paper(
        &self,
        school_id: &SchoolId,
        paper_id: &str,
    ) -> Result<Option<item_ports::PaperRecord>, ItemError> {
        let row: Option<PaperRow> = sqlx::query_as(
            "SELECT paper_id, school_id, repo_id, commit_hash, ref_name, sid, seed, doc_hash, object_key, blueprint, plan, questions, created_by, created_at \
             FROM paper WHERE school_id = $1 AND paper_id = $2",
        )
        .bind(school_id)
        .bind(paper_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        row.map(to_paper).transpose()
    }

    async fn get_by_ref(
        &self,
        school_id: &SchoolId,
        paper_id: &str,
        commit: &str,
        sid: &str,
    ) -> Result<Option<item_ports::PaperRecord>, ItemError> {
        let row: Option<PaperRow> = sqlx::query_as(
            "SELECT paper_id, school_id, repo_id, commit_hash, ref_name, sid, seed, doc_hash, object_key, blueprint, plan, questions, created_by, created_at \
             FROM paper WHERE school_id = $1 AND paper_id = $2 AND commit_hash = $3 AND sid = $4",
        )
        .bind(school_id)
        .bind(paper_id)
        .bind(commit)
        .bind(sid)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        row.map(to_paper).transpose()
    }
}

#[derive(FromRow)]
struct PaperTaskRow {
    task_id: String,
    school_id: String,
    status: String,
    progress: i32,
    plan: Option<Value>,
    error_code: Option<String>,
    created_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

fn parse_task_status(raw: &str) -> PaperTaskStatus {
    match raw {
        "pending" => PaperTaskStatus::Pending,
        "running" => PaperTaskStatus::Running,
        "completed" => PaperTaskStatus::Completed,
        "cancelled" => PaperTaskStatus::Cancelled,
        "failed" => PaperTaskStatus::Failed,
        _ => PaperTaskStatus::Failed,
    }
}

fn task_status_str(status: PaperTaskStatus) -> &'static str {
    match status {
        PaperTaskStatus::Pending => "pending",
        PaperTaskStatus::Running => "running",
        PaperTaskStatus::Completed => "completed",
        PaperTaskStatus::Cancelled => "cancelled",
        PaperTaskStatus::Failed => "failed",
    }
}

fn to_paper_task(row: PaperTaskRow) -> Result<PaperTask, ItemError> {
    let plan = row
        .plan
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| ItemError::Internal)?;
    Ok(PaperTask {
        task_id: row.task_id,
        school_id: row.school_id,
        status: parse_task_status(&row.status),
        progress: row.progress as u8,
        plan,
        error_code: row.error_code,
        created_at: row.created_at,
        finished_at: row.finished_at,
    })
}

#[async_trait]
impl item_ports::PaperTaskStore for PgStore {
    async fn create_task(&self, task: &PaperTask) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO paper_task(task_id, school_id, status, progress, plan, error_code, created_at, finished_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (task_id) DO NOTHING",
        )
        .bind(&task.task_id)
        .bind(&task.school_id)
        .bind(task_status_str(task.status))
        .bind(task.progress as i32)
        .bind(task.plan.as_ref().map(serde_json::to_value).transpose().map_err(|_| ItemError::Internal)?)
        .bind(&task.error_code)
        .bind(task.created_at)
        .bind(task.finished_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn update_task(
        &self,
        school_id: &SchoolId,
        task: &PaperTask,
    ) -> Result<(), ItemError> {
        // 终态不可被 worker 回写覆盖：§4 取消优先于求解结果。
        sqlx::query(
            "UPDATE paper_task SET status=$3, progress=$4, plan=$5, error_code=$6, finished_at=$7 \
             WHERE task_id=$1 AND school_id=$2 AND status IN ('pending','running')",
        )
        .bind(&task.task_id)
        .bind(school_id)
        .bind(task_status_str(task.status))
        .bind(task.progress as i32)
        .bind(task.plan.as_ref().map(serde_json::to_value).transpose().map_err(|_| ItemError::Internal)?)
        .bind(&task.error_code)
        .bind(task.finished_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_task(
        &self,
        school_id: &SchoolId,
        task_id: &str,
    ) -> Result<Option<PaperTask>, ItemError> {
        let row: Option<PaperTaskRow> = sqlx::query_as(
            "SELECT task_id, school_id, status, progress, plan, error_code, created_at, finished_at \
             FROM paper_task WHERE school_id=$1 AND task_id=$2",
        )
        .bind(school_id)
        .bind(task_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        row.map(to_paper_task).transpose()
    }

    async fn request_cancel(
        &self,
        school_id: &SchoolId,
        task_id: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, ItemError> {
        // 单条 UPDATE 原子完成：只有 pending/running 才能转为 cancelled，
        // 首次取消才返回 true；清空 plan 与 progress 落实 §4 语义。
        let rows = sqlx::query(
            "UPDATE paper_task SET status='cancelled', progress=0, plan=NULL, \
             cancel_requested=true, finished_at=$3 \
             WHERE school_id=$1 AND task_id=$2 AND status IN ('pending','running')",
        )
        .bind(school_id)
        .bind(task_id)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows.rows_affected() > 0)
    }

    async fn is_cancel_requested(
        &self,
        school_id: &SchoolId,
        task_id: &str,
    ) -> Result<bool, ItemError> {
        let row: Option<(bool,)> = sqlx::query_as(
            "SELECT cancel_requested FROM paper_task WHERE school_id=$1 AND task_id=$2",
        )
        .bind(school_id)
        .bind(task_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.is_some_and(|(flag,)| flag))
    }
}

#[async_trait]
impl item_ports::CapabilityAuditStore for PgStore {
    async fn record_issue(&self, audit: &item_ports::CapabilityAudit) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO capability_audit(jti, school_id, paper_id, actor, audience, expires_at, created_at, revoked_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (jti) DO NOTHING",
        )
        .bind(&audit.jti)
        .bind(&audit.school_id)
        .bind(&audit.paper_id)
        .bind(&audit.actor)
        .bind(&audit.audience)
        .bind(audit.expires_at)
        .bind(audit.created_at)
        .bind(audit.revoked_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn record_revoke(
        &self,
        school_id: &SchoolId,
        jti: &str,
        at: DateTime<Utc>,
    ) -> Result<(), ItemError> {
        sqlx::query(
            "UPDATE capability_audit SET revoked_at = $1 WHERE school_id = $2 AND jti = $3",
        )
        .bind(at)
        .bind(school_id)
        .bind(jti)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_audit(
        &self,
        school_id: &SchoolId,
        jti: &str,
    ) -> Result<Option<item_ports::CapabilityAudit>, ItemError> {
        let row: Option<AuditRow> = sqlx::query_as(
            "SELECT jti, school_id, paper_id, actor, audience, expires_at, created_at, revoked_at \
             FROM capability_audit WHERE school_id = $1 AND jti = $2",
        )
        .bind(school_id)
        .bind(jti)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.map(|row| item_ports::CapabilityAudit {
            jti: row.jti,
            school_id: row.school_id,
            paper_id: row.paper_id,
            actor: row.actor,
            audience: row.audience,
            expires_at: row.expires_at,
            created_at: row.created_at,
            revoked_at: row.revoked_at,
        }))
    }
}

fn to_outbox(row: OutboxRow) -> Result<OutboxEvent, ItemError> {
    let actor: Actor = serde_json::from_value(row.actor).map_err(|_| storage_error())?;
    let payload: EventPayload = serde_json::from_value(row.payload).map_err(|_| storage_error())?;
    Ok(OutboxEvent {
        seq: row.seq,
        envelope: EventEnvelope {
            event_id: row.event_id,
            schema_version: row.schema_version as u32,
            occurred_at: row.occurred_at,
            actor,
            payload,
            causes: vec![],
        },
        depends_on: row.depends_on,
        acked_at: row.acked_at,
        created_at: row.created_at,
    })
}

#[async_trait]
impl item_ports::OutboxStore for PgStore {
    async fn append(&self, school_id: &SchoolId, event: &OutboxEvent) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO event_outbox(event_id, school_id, topic, schema_version, occurred_at, actor, payload, depends_on, created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (event_id) DO NOTHING",
        )
        .bind(&event.envelope.event_id)
        .bind(school_id)
        .bind(event.envelope.topic())
        .bind(event.envelope.schema_version as i32)
        .bind(event.envelope.occurred_at)
        .bind(serde_json::to_value(&event.envelope.actor).map_err(|_| storage_error())?)
        .bind(serde_json::to_value(&event.envelope.payload).map_err(|_| storage_error())?)
        .bind(&event.depends_on)
        .bind(event.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn list_pending(
        &self,
        school_id: &SchoolId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<OutboxEvent>, ItemError> {
        let rows: Vec<OutboxRow> = sqlx::query_as(
            "SELECT seq, event_id, schema_version, occurred_at, actor, payload, depends_on, acked_at, created_at \
             FROM event_outbox e \
             WHERE e.school_id = $1 AND e.seq > $2 AND e.acked_at IS NULL \
               AND NOT EXISTS ( \
                 SELECT 1 FROM unnest(e.depends_on) AS dep(dep_id) \
                 WHERE NOT EXISTS ( \
                   SELECT 1 FROM event_outbox a \
                   WHERE a.event_id = dep.dep_id AND a.school_id = e.school_id AND a.acked_at IS NOT NULL \
                 ) \
               ) \
             ORDER BY e.seq LIMIT $3",
        )
        .bind(school_id)
        .bind(after_seq)
        .bind(limit.clamp(1, 200) as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        rows.into_iter().map(to_outbox).collect()
    }

    async fn ack(&self, school_id: &SchoolId, event_id: &str) -> Result<bool, ItemError> {
        let result = sqlx::query(
            "UPDATE event_outbox SET acked_at = now() \
             WHERE school_id = $1 AND event_id = $2 AND acked_at IS NULL",
        )
        .bind(school_id)
        .bind(event_id)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(result.rows_affected() > 0)
    }
}

#[async_trait]
impl item_ports::FormulaAssetStore for PgStore {
    async fn put_reviewed(&self, record: &FormulaAssetRecord) -> Result<(), ItemError> {
        if !record.asset.is_reviewed() || record.asset.latex.contains("$$?$$") {
            return Err(ItemError::InvalidArgument);
        }
        sqlx::query(
            "INSERT INTO formula_asset(asset_id, school_id, content_hash, latex, svg_ref, source_mistake_id, reviewed_by, reviewed_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (asset_id) DO UPDATE SET \
             latex = EXCLUDED.latex, content_hash = EXCLUDED.content_hash, svg_ref = EXCLUDED.svg_ref, \
             reviewed_by = EXCLUDED.reviewed_by, reviewed_at = EXCLUDED.reviewed_at",
        )
        .bind(&record.asset.asset_id)
        .bind(&record.school_id)
        .bind(&record.asset.content_hash)
        .bind(&record.asset.latex)
        .bind(&record.asset.svg)
        .bind(&record.asset.source_mistake_id)
        .bind(&record.asset.reviewed_by)
        .bind(record.reviewed_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_reviewed(
        &self,
        school_id: &SchoolId,
        asset_id: &str,
    ) -> Result<Option<FormulaAssetRecord>, ItemError> {
        let row: Option<FormulaAssetRow> = sqlx::query_as(
            "SELECT school_id, asset_id, content_hash, latex, svg_ref, source_mistake_id, reviewed_by, reviewed_at \
             FROM formula_asset WHERE school_id = $1 AND asset_id = $2",
        )
        .bind(school_id)
        .bind(asset_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.map(|row| FormulaAssetRecord {
            school_id: row.school_id,
            asset: FormulaAsset {
                asset_id: row.asset_id,
                content_hash: row.content_hash,
                latex: row.latex,
                svg: row.svg_ref,
                source_mistake_id: row.source_mistake_id,
                reviewed_by: row.reviewed_by,
            },
            reviewed_at: row.reviewed_at,
        }))
    }

    async fn list_reviewed(
        &self,
        school_id: &SchoolId,
    ) -> Result<Vec<FormulaAssetRecord>, ItemError> {
        let rows: Vec<FormulaAssetRow> = sqlx::query_as(
            "SELECT school_id, asset_id, content_hash, latex, svg_ref, source_mistake_id, reviewed_by, reviewed_at \
             FROM formula_asset WHERE school_id = $1 ORDER BY reviewed_at DESC LIMIT 200",
        )
        .bind(school_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| FormulaAssetRecord {
                school_id: row.school_id,
                asset: FormulaAsset {
                    asset_id: row.asset_id,
                    content_hash: row.content_hash,
                    latex: row.latex,
                    svg: row.svg_ref,
                    source_mistake_id: row.source_mistake_id,
                    reviewed_by: row.reviewed_by,
                },
                reviewed_at: row.reviewed_at,
            })
            .collect())
    }
}

#[async_trait]
impl L3SecretStore for PgStore {
    async fn put_secret(&self, record: &L3SecretRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO item_l3_secret(school_id, stable_id, key_id, ciphertext, created_at) \
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT (school_id, stable_id) DO UPDATE SET \
             key_id = EXCLUDED.key_id, ciphertext = EXCLUDED.ciphertext, created_at = EXCLUDED.created_at",
        )
        .bind(&record.school_id)
        .bind(&record.stable_id)
        .bind(&record.key_id)
        .bind(&record.ciphertext)
        .bind(record.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn get_secret(
        &self,
        school_id: &SchoolId,
        stable_id: &StableId,
    ) -> Result<Option<L3SecretRecord>, ItemError> {
        let row: Option<L3Row> = sqlx::query_as(
            "SELECT school_id, stable_id, key_id, ciphertext, created_at FROM item_l3_secret \
             WHERE school_id = $1 AND stable_id = $2",
        )
        .bind(school_id)
        .bind(stable_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(row.map(|row| L3SecretRecord {
            school_id: row.school_id,
            stable_id: row.stable_id,
            key_id: row.key_id,
            ciphertext: row.ciphertext,
            created_at: row.created_at,
        }))
    }
}

#[async_trait]
impl AuditStore for PgStore {
    async fn append(&self, record: &AuditRecord) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO audit_log(audit_id, school_id, actor, action, subject, payload_hash, created_at) \
             VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (audit_id) DO NOTHING",
        )
        .bind(&record.audit_id)
        .bind(&record.school_id)
        .bind(&record.actor)
        .bind(&record.action)
        .bind(&record.subject)
        .bind(&record.payload_hash)
        .bind(record.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn list(
        &self,
        school_id: &SchoolId,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AuditRecord>, ItemError> {
        let rows: Vec<SecurityAuditRow> = sqlx::query_as(
            "SELECT audit_id, school_id, actor, action, subject, payload_hash, created_at \
             FROM audit_log WHERE school_id = $1 AND ($2::text IS NULL OR audit_id > $2) \
             ORDER BY audit_id LIMIT $3",
        )
        .bind(school_id)
        .bind(after)
        .bind(limit.clamp(1, 200) as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| AuditRecord {
                audit_id: row.audit_id,
                school_id: row.school_id,
                actor: row.actor,
                action: row.action,
                subject: row.subject,
                payload_hash: row.payload_hash,
                created_at: row.created_at,
            })
            .collect())
    }
}

#[async_trait]
impl ReviewStore for PgStore {
    async fn record_decision(&self, decision: &ReviewDecision) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO review_approval(operation_id, school_id, reviewer, approved, reason, created_at) \
             VALUES ($1,$2,$3,$4,$5,$6) \
             ON CONFLICT (operation_id, reviewer) DO UPDATE SET \
             approved = EXCLUDED.approved, reason = EXCLUDED.reason, created_at = EXCLUDED.created_at",
        )
        .bind(&decision.operation_id)
        .bind(&decision.school_id)
        .bind(&decision.reviewer)
        .bind(decision.approved)
        .bind(&decision.reason)
        .bind(decision.created_at)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn list_decisions(
        &self,
        school_id: &SchoolId,
        operation_id: &str,
    ) -> Result<Vec<ReviewDecision>, ItemError> {
        let rows: Vec<ReviewRow> = sqlx::query_as(
            "SELECT operation_id, school_id, reviewer, approved, reason, created_at \
             FROM review_approval WHERE school_id = $1 AND operation_id = $2 ORDER BY reviewer",
        )
        .bind(school_id)
        .bind(operation_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| ReviewDecision {
                operation_id: row.operation_id,
                school_id: row.school_id,
                reviewer: row.reviewer,
                approved: row.approved,
                reason: row.reason,
                created_at: row.created_at,
            })
            .collect())
    }
}

#[async_trait]
impl KnowledgeTreeStore for PgStore {
    async fn put_node(&self, node: &KnowledgeNode) -> Result<(), ItemError> {
        sqlx::query(
            "INSERT INTO knowledge_node(school_id, node_id, parent_id, label, path, textbook_tag, sort_order) \
             VALUES ($1,$2,$3,$4,$5,$6,$7) \
             ON CONFLICT (school_id, node_id) DO UPDATE SET \
             parent_id = EXCLUDED.parent_id, label = EXCLUDED.label, path = EXCLUDED.path, \
             textbook_tag = EXCLUDED.textbook_tag, sort_order = EXCLUDED.sort_order",
        )
        .bind(&node.school_id)
        .bind(&node.node_id)
        .bind(&node.parent_id)
        .bind(&node.label)
        .bind(&node.path)
        .bind(&node.textbook_tag)
        .bind(node.sort_order)
        .execute(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(())
    }

    async fn list_nodes(&self, school_id: &SchoolId) -> Result<Vec<KnowledgeNode>, ItemError> {
        let rows: Vec<KnowledgeNodeRow> = sqlx::query_as(
            "SELECT school_id, node_id, parent_id, label, path, textbook_tag, sort_order \
             FROM knowledge_node WHERE school_id = $1 ORDER BY path",
        )
        .bind(school_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|row| KnowledgeNode {
                school_id: row.school_id,
                node_id: row.node_id,
                parent_id: row.parent_id,
                label: row.label,
                path: row.path,
                textbook_tag: row.textbook_tag,
                sort_order: row.sort_order,
            })
            .collect())
    }
}

/// 占位 IdGenerator 仅为 API 层装配提供默认实现；生产由 uuid 适配器注入。
pub struct UuidIds;

impl IdGenerator for UuidIds {
    fn new_id(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }
}

#[derive(FromRow)]
struct ItemStatRow {
    school_id: String,
    stable_id: String,
    used_count: i32,
    minutes: i32,
    correct_rate: f64,
    discrimination: f64,
    updated_at: DateTime<Utc>,
}

#[async_trait]
impl item_ports::ItemStatsStore for PgStore {
    async fn upsert_item_stats(
        &self,
        school_id: &SchoolId,
        event_id: &str,
        entries: &[item_ports::ItemStatEntry],
    ) -> Result<bool, ItemError> {
        if event_id.trim().is_empty() || !entries.iter().all(item_ports::ItemStatEntry::is_valid) {
            return Err(ItemError::InvalidArgument);
        }
        let mut tx = self.pool.begin().await.map_err(|_| storage_error())?;
        // 兼容启用 RLS 的非 superuser 角色：同一事务内绑定当前租户。
        sqlx::query("SELECT set_config('app.school_id', $1, true)")
            .bind(school_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| storage_error())?;
        let claimed = sqlx::query(
            "INSERT INTO item_stats_event (school_id, event_id) VALUES ($1, $2) \
             ON CONFLICT (school_id, event_id) DO NOTHING",
        )
        .bind(school_id)
        .bind(event_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| storage_error())?;
        if claimed.rows_affected() == 0 {
            tx.commit().await.map_err(|_| storage_error())?;
            return Ok(false);
        }
        for entry in entries {
            sqlx::query(
                "INSERT INTO item_stats (school_id, stable_id, used_count, minutes, correct_rate, discrimination, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, now()) \
                 ON CONFLICT (school_id, stable_id) DO UPDATE SET \
                   used_count = item_stats.used_count + EXCLUDED.used_count, \
                   minutes = EXCLUDED.minutes, \
                   correct_rate = EXCLUDED.correct_rate, \
                   discrimination = EXCLUDED.discrimination, \
                   updated_at = now()",
            )
            .bind(school_id)
            .bind(&entry.stable_id)
            .bind(entry.used_count)
            .bind(entry.minutes)
            .bind(entry.correct_rate)
            .bind(entry.discrimination)
            .execute(&mut *tx)
            .await
            .map_err(|_| storage_error())?;
        }
        tx.commit().await.map_err(|_| storage_error())?;
        Ok(true)
    }

    async fn list_item_stats(
        &self,
        school_id: &SchoolId,
    ) -> Result<Vec<item_ports::ItemStatRecord>, ItemError> {
        let rows: Vec<ItemStatRow> = sqlx::query_as(
            "SELECT school_id, stable_id, used_count, minutes, correct_rate, discrimination, updated_at \
             FROM item_stats WHERE school_id = $1 ORDER BY stable_id",
        )
        .bind(school_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| storage_error())?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let quality_score = item_ports::dto::compute_quality_score(
                    r.correct_rate,
                    r.discrimination,
                    r.used_count,
                );
                item_ports::ItemStatRecord {
                    school_id: r.school_id,
                    stable_id: r.stable_id,
                    used_count: r.used_count,
                    minutes: r.minutes,
                    correct_rate: r.correct_rate,
                    discrimination: r.discrimination,
                    quality_score,
                    updated_at: r.updated_at,
                }
            })
            .collect())
    }
}
