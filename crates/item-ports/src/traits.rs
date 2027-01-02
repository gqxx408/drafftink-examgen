//! 端口（traits）。core 只面向这些 trait 编排，不依赖任何具体实现。
//! 所有查询都带 school_id，存储实现必须强制拼入数据域条件，默认拒绝。

use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::{
    error::ItemError, AuditRecord, BlobRecord, CandidateItem, CapabilityAudit, CommitRecord,
    FormulaAssetRecord, ItemRecord, ItemStatEntry, ItemStatRecord, KnowledgeNode, L3SecretRecord,
    MergeConflict, MergeRequest, ObjectHash, OutboxEvent, Page, PaperRecord, PaperTask,
    RefRecord, ReflogRecord, Repo, RepoId, ReviewDecision, SchoolId, SearchFilter, SearchHit, StableId,
    TreeRecord,
};

/// 时间由外部注入，core 不取系统时钟，便于用固定时钟做可复现测试。
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

pub trait IdGenerator: Send + Sync {
    fn new_id(&self) -> String;
}

#[async_trait]
pub trait RepoStore: Send + Sync {
    async fn create_repo(&self, repo: &Repo) -> Result<(), ItemError>;
    async fn get_repo(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
    ) -> Result<Option<Repo>, ItemError>;
    async fn list_repos(&self, school_id: &SchoolId) -> Result<Vec<Repo>, ItemError>;
    async fn write_item(&self, item: &ItemRecord) -> Result<(), ItemError>;
    async fn get_item(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        stable_id: &StableId,
    ) -> Result<Option<ItemRecord>, ItemError>;
}

/// Git 对象层。写操作幂等：同 hash 重复写入不产生新对象。
#[async_trait]
pub trait GitStore: Send + Sync {
    async fn put_blob(&self, blob: &BlobRecord) -> Result<(), ItemError>;
    async fn get_blob(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<BlobRecord>, ItemError>;
    async fn put_tree(&self, tree: &TreeRecord) -> Result<(), ItemError>;
    async fn get_tree(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<TreeRecord>, ItemError>;
    async fn put_commit(&self, commit: &CommitRecord) -> Result<(), ItemError>;
    async fn get_commit(
        &self,
        school_id: &SchoolId,
        hash: &ObjectHash,
    ) -> Result<Option<CommitRecord>, ItemError>;
    async fn get_ref(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        name: &str,
    ) -> Result<Option<RefRecord>, ItemError>;
    /// CAS 更新 ref；expected_old 为 None 表示目标 ref 必须不存在。
    async fn set_ref(
        &self,
        reference: &RefRecord,
        expected_old: Option<&ObjectHash>,
    ) -> Result<(), ItemError>;
    async fn append_reflog(&self, entry: &ReflogRecord) -> Result<(), ItemError>;
    async fn list_commits(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        limit: usize,
    ) -> Result<Vec<CommitRecord>, ItemError>;
    /// 从 heads 可达的 commit → parent_hashes，供 domain 层求 merge-base（纯逻辑）。
    async fn ancestors(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        heads: &[ObjectHash],
    ) -> Result<HashMap<ObjectHash, Vec<ObjectHash>>, ItemError>;
}

#[async_trait]
pub trait MrStore: Send + Sync {
    async fn create_mr(&self, mr: &MergeRequest) -> Result<(), ItemError>;
    async fn get_mr(
        &self,
        school_id: &SchoolId,
        mr_id: &str,
    ) -> Result<Option<MergeRequest>, ItemError>;
    async fn update_mr(&self, mr: &MergeRequest) -> Result<(), ItemError>;
    async fn put_conflicts(&self, conflicts: &[MergeConflict]) -> Result<(), ItemError>;
    async fn list_conflicts(
        &self,
        school_id: &SchoolId,
        mr_id: &str,
    ) -> Result<Vec<MergeConflict>, ItemError>;
}

/// 组卷候选来源：从指定 ref 的 tree 中取出题目 blob 与质量分。
#[async_trait]
pub trait CandidateSource: Send + Sync {
    async fn collect_candidates(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        ref_name: &str,
    ) -> Result<Vec<CandidateItem>, ItemError>;
}

/// 题库检索。实现必须强制 school_id / repo_id 条件，且不得返回 L3 字段。
#[async_trait]
pub trait ItemQuery: Send + Sync {
    async fn search(
        &self,
        school_id: &SchoolId,
        repo_id: &RepoId,
        filter: &SearchFilter,
    ) -> Result<Page<SearchHit>, ItemError>;
}

/// 已发布试卷与试卷卡引用的持久化。
#[async_trait]
pub trait PaperStore: Send + Sync {
    async fn create_paper(&self, paper: &PaperRecord) -> Result<(), ItemError>;
    async fn get_paper(
        &self,
        school_id: &SchoolId,
        paper_id: &str,
    ) -> Result<Option<PaperRecord>, ItemError>;
    /// 深链三元组 (paperId, commit, sid) 必须全部匹配才返回。
    async fn get_by_ref(
        &self,
        school_id: &SchoolId,
        paper_id: &str,
        commit: &str,
        sid: &str,
    ) -> Result<Option<PaperRecord>, ItemError>;
}

/// 卡券签发与撤销的审计留痕（签名与撤销状态仍以 drafftink-id 为准）。
#[async_trait]
pub trait CapabilityAuditStore: Send + Sync {
    async fn record_issue(&self, audit: &CapabilityAudit) -> Result<(), ItemError>;
    async fn record_revoke(
        &self,
        school_id: &SchoolId,
        jti: &str,
        at: DateTime<Utc>,
    ) -> Result<(), ItemError>;
    async fn get_audit(
        &self,
        school_id: &SchoolId,
        jti: &str,
    ) -> Result<Option<CapabilityAudit>, ItemError>;
}

/// 本地 outbox：按 event_id 幂等追加、按 seq 游标拉取可投递事件、按 event_id 确认。
#[async_trait]
pub trait OutboxStore: Send + Sync {
    async fn append(&self, school_id: &SchoolId, event: &OutboxEvent) -> Result<(), ItemError>;
    /// 只返回 seq > after 且依赖事件都已确认的事件。
    async fn list_pending(
        &self,
        school_id: &SchoolId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<OutboxEvent>, ItemError>;
    /// 首次确认返回 true，重复确认返回 false（幂等）。
    async fn ack(&self, school_id: &SchoolId, event_id: &str) -> Result<bool, ItemError>;
}

/// 已校对公式资产存储。put 仅接受 `reviewed_by` 非空的真值资产。
#[async_trait]
pub trait FormulaAssetStore: Send + Sync {
    async fn put_reviewed(&self, record: &FormulaAssetRecord) -> Result<(), ItemError>;
    async fn get_reviewed(
        &self,
        school_id: &SchoolId,
        asset_id: &str,
    ) -> Result<Option<FormulaAssetRecord>, ItemError>;
    async fn list_reviewed(
        &self,
        school_id: &SchoolId,
    ) -> Result<Vec<FormulaAssetRecord>, ItemError>;
}

/// 组卷任务共享存储：多实例部署时任务状态与取消标志跨实例可见。
#[async_trait]
pub trait PaperTaskStore: Send + Sync {
    async fn create_task(&self, task: &PaperTask) -> Result<(), ItemError>;
    async fn update_task(&self, school_id: &SchoolId, task: &PaperTask)
        -> Result<(), ItemError>;
    async fn get_task(
        &self,
        school_id: &SchoolId,
        task_id: &str,
    ) -> Result<Option<PaperTask>, ItemError>;
    /// 首次取消返回 true；已结束或不存在返回 false。
    /// 原子置位 cancel_requested 并清空 plan / progress，供 worker 检查点读取。
    async fn request_cancel(
        &self,
        school_id: &SchoolId,
        task_id: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, ItemError>;
    /// worker 检查点：读取跨实例取消标志。
    async fn is_cancel_requested(
        &self,
        school_id: &SchoolId,
        task_id: &str,
    ) -> Result<bool, ItemError>;
}

/// L3 字段加解密。密钥由外部注入，aad 绑定学校 / 题目 / key_id，防止密文跨上下文重放。
pub trait L3Cipher: Send + Sync {
    fn key_id(&self) -> &str;
    fn encrypt(&self, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>, ItemError>;
    fn decrypt(&self, ciphertext: &[u8], aad: &[u8]) -> Result<Vec<u8>, ItemError>;
}

/// L3 密文存储。明文绝不进入此接口。
#[async_trait]
pub trait L3SecretStore: Send + Sync {
    async fn put_secret(&self, record: &L3SecretRecord) -> Result<(), ItemError>;
    async fn get_secret(
        &self,
        school_id: &SchoolId,
        stable_id: &StableId,
    ) -> Result<Option<L3SecretRecord>, ItemError>;
}

/// append-only 审计。实现必须禁止 UPDATE / DELETE。
#[async_trait]
pub trait AuditStore: Send + Sync {
    async fn append(&self, record: &AuditRecord) -> Result<(), ItemError>;
    async fn list(
        &self,
        school_id: &SchoolId,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AuditRecord>, ItemError>;
}

/// 多级知识点树。所有查询强制 school_id 条件。
#[async_trait]
pub trait KnowledgeTreeStore: Send + Sync {
    async fn put_node(&self, node: &KnowledgeNode) -> Result<(), ItemError>;
    async fn list_nodes(&self, school_id: &SchoolId) -> Result<Vec<KnowledgeNode>, ItemError>;
}

/// 双人复核决定存储。
#[async_trait]
pub trait ReviewStore: Send + Sync {
    async fn record_decision(&self, decision: &ReviewDecision) -> Result<(), ItemError>;
    async fn list_decisions(
        &self,
        school_id: &SchoolId,
        operation_id: &str,
    ) -> Result<Vec<ReviewDecision>, ItemError>;
}

/// CTT 题目质量统计（P3 质量分回写闭环）。
#[async_trait]
pub trait ItemStatsStore: Send + Sync {
    /// 按 `(school_id, event_id)` 幂等应用一批题目统计；返回 `true` 表示首次应用（已写库），
    /// `false` 表示事件已处理（幂等重放，不再累计 `used_count` 或覆盖统计）。
    async fn upsert_item_stats(
        &self,
        school_id: &SchoolId,
        event_id: &str,
        entries: &[ItemStatEntry],
    ) -> Result<bool, ItemError>;
    async fn list_item_stats(&self, school_id: &SchoolId)
        -> Result<Vec<ItemStatRecord>, ItemError>;
}
