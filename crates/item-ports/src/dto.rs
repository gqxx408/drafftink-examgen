//! 题库跨端 DTO。字段统一 camelCase，与 contracts / Tauri command / API wire 一致。
//! 本文件只定义数据结构，不含任何 I/O。

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use drafftink_contracts::{ActorId, EventEnvelope, FormulaAsset, SchoolId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type RepoId = String;
pub type StableId = String;
pub type ObjectHash = String;
pub type MrId = String;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Easy,
    #[default]
    Medium,
    Hard,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ItemType {
    #[default]
    Choice,
    Fill,
    Essay,
    Judgment,
    ShortAnswer,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OptionEntry {
    pub id: String,
    pub text: String,
}

/// 题目内容。字段级三方合并作用于 `serde_json::to_value(self)` 的结果；
/// `extra` 保留校本扩展字段，避免版本升级时丢字段。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemContent {
    pub stem: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionEntry>,
    pub answer: String,
    #[serde(default)]
    pub analysis: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge_points: Vec<String>,
    #[serde(default)]
    pub difficulty: Difficulty,
    #[serde(default)]
    pub item_type: ItemType,
    #[serde(default)]
    pub score: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl ItemContent {
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub repo_id: RepoId,
    pub school_id: SchoolId,
    pub name: String,
    pub default_branch: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ItemRecord {
    pub stable_id: StableId,
    pub repo_id: RepoId,
    pub school_id: SchoolId,
    pub current_blob: ObjectHash,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BlobKind {
    Item,
    FormulaAsset,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlobRecord {
    pub hash: ObjectHash,
    pub school_id: SchoolId,
    pub kind: BlobKind,
    pub content: Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TreeRecord {
    pub hash: ObjectHash,
    pub school_id: SchoolId,
    /// 路径即题目稳定 ID；本批次用扁平 tree，分层 tree 的结构共享留待后续版本。
    pub entries: BTreeMap<StableId, ObjectHash>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommitRecord {
    pub hash: ObjectHash,
    pub school_id: SchoolId,
    pub repo_id: RepoId,
    pub tree_hash: ObjectHash,
    pub parent_hashes: Vec<ObjectHash>,
    pub author: ActorId,
    pub message: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RefRecord {
    pub school_id: SchoolId,
    pub repo_id: RepoId,
    pub name: String,
    pub target_hash: ObjectHash,
    pub is_branch: bool,
    pub protected: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReflogRecord {
    pub school_id: SchoolId,
    pub repo_id: RepoId,
    pub ref_name: String,
    pub old_hash: Option<ObjectHash>,
    pub new_hash: ObjectHash,
    pub actor: ActorId,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MrStatus {
    #[default]
    Open,
    Conflict,
    Merged,
    Closed,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MergeRequest {
    pub mr_id: MrId,
    pub school_id: SchoolId,
    pub repo_id: RepoId,
    pub source_ref: String,
    pub target_ref: String,
    pub status: MrStatus,
    pub base_hash: Option<ObjectHash>,
    pub author: ActorId,
    pub reviewer: Option<ActorId>,
    pub created_at: DateTime<Utc>,
}

/// 冲突以 JSON Pointer 标记，三方值留在存储层供 UI 逐字段选择。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MergeConflict {
    pub mr_id: MrId,
    pub stable_id: StableId,
    pub pointer: String,
    pub base_value: Option<Value>,
    pub ours_value: Option<Value>,
    pub theirs_value: Option<Value>,
    pub resolution: Option<Value>,
    pub resolved: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeQuota {
    /// 知识点路径，如 "数学/一元二次方程/根的判别式"。
    pub path: String,
    pub count: usize,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DifficultyMix {
    pub easy: usize,
    pub medium: usize,
    pub hard: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TypeQuota {
    pub item_type: ItemType,
    pub count: usize,
}

/// 双向细目表：知识点 × 难度 × 题型 × 分值约束。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Blueprint {
    pub school_id: SchoolId,
    pub repo_id: RepoId,
    /// 分支或 tag；同一 ref + 同一 seed 保证试卷可复现。
    pub ref_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge_quotas: Vec<KnowledgeQuota>,
    #[serde(default)]
    pub difficulty_mix: DifficultyMix,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_quotas: Vec<TypeQuota>,
    pub total_score: i32,
    pub max_minutes: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclusions: Vec<StableId>,
    pub seed: u64,
}

/// 多级知识点节点：章 → 节 → 考点。`path` 用 `/` 分隔，与组卷 KnowledgeQuota.path 一致。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeNode {
    pub school_id: SchoolId,
    pub node_id: String,
    pub parent_id: Option<String>,
    pub label: String,
    pub path: String,
    /// 教材版本标记，例如「人教版七下」。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub textbook_tag: Option<String>,
    #[serde(default)]
    pub sort_order: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CandidateItem {
    pub stable_id: StableId,
    pub blob_hash: ObjectHash,
    pub content: ItemContent,
    /// CTT 质量分：正确率 / 区分度 / 时效 / 使用次数综合，越高越优先。
    pub quality_score: f64,
    pub used_count: u32,
    pub minutes: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlannedItem {
    pub stable_id: StableId,
    pub blob_hash: ObjectHash,
    pub score: i32,
    pub minutes: i32,
    pub knowledge_path: String,
    pub difficulty: Difficulty,
    pub item_type: ItemType,
    pub locked: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CoverageReport {
    pub knowledge_hits: BTreeMap<String, usize>,
    pub difficulty_hits: BTreeMap<String, usize>,
    pub type_hits: BTreeMap<String, usize>,
    pub total_score: i32,
    pub estimated_minutes: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaperPlan {
    pub items: Vec<PlannedItem>,
    pub coverage: CoverageReport,
    pub seed: u64,
    /// 蓝图偏差 + 难度偏差 + 重复惩罚 + 超时惩罚，越低越好。
    pub fitness: f64,
}

/// 公式入库请求。OCR 草稿不构成真值，必须由调用方提供 reviewed_by。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FormulaReview {
    pub asset_id: String,
    pub content_hash: String,
    pub latex: String,
    pub svg_ref: String,
    pub source_mistake_id: String,
    pub reviewed_by: ActorId,
}

fn default_page_size() -> usize {
    20
}

/// 题库检索条件。关键词由 item-search 转成 tsquery 参数，不拼接 SQL。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchFilter {
    pub keyword: String,
    pub knowledge_path: Option<String>,
    pub difficulty: Option<Difficulty>,
    pub item_type: Option<ItemType>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_page_size")]
    pub limit: usize,
}

/// 检索结果只包含 L2 公开字段；答案、解析与成绩明细（L3）不进索引也不返回。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub stable_id: StableId,
    pub blob_hash: ObjectHash,
    pub stem: String,
    pub knowledge_points: Vec<String>,
    pub difficulty: Difficulty,
    pub item_type: ItemType,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub total: usize,
    pub items: Vec<T>,
    pub offset: usize,
    pub limit: usize,
}

/// 导出快照中的题目内容。答案只用于教师版，学生版 ODF 只生成答题卡空位。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExportQuestion {
    pub stable_id: StableId,
    pub stem: String,
    pub answer: String,
    /// 教师版答案解析；学生版导出绝不写入正文。默认空串兼容旧快照。
    #[serde(default)]
    pub analysis: String,
    pub options: Vec<(String, String)>,
    pub score: i32,
    pub minutes: i32,
}

/// 已发布试卷的不可变记录。plan 与 questions 随记录保存，保证按引用可重放导出。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaperRecord {
    pub paper_id: String,
    pub school_id: SchoolId,
    pub repo_id: RepoId,
    pub commit_hash: ObjectHash,
    pub ref_name: String,
    /// 试卷卡短 ID，取 doc_hash 前 16 位。
    pub sid: String,
    pub seed: u64,
    pub doc_hash: String,
    pub object_key: String,
    pub blueprint: Blueprint,
    pub plan: PaperPlan,
    pub questions: Vec<ExportQuestion>,
    pub created_by: ActorId,
    pub created_at: DateTime<Utc>,
}

/// 试卷卡深链载荷：只传引用，不传题目正文。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PaperCard {
    pub paper_id: String,
    pub commit: ObjectHash,
    pub sid: String,
    pub doc_hash: String,
    pub audience: String,
}

/// 卡券签发留痕。撤销状态以身份源为准，本地记录只作审计。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityAudit {
    pub jti: String,
    pub school_id: SchoolId,
    pub paper_id: String,
    pub actor: ActorId,
    pub audience: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

/// OCR 公式占位槽。占位本身不是真值，必须经人工确认后指向 FormulaAsset。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FormulaSlot {
    pub slot_id: String,
    /// 固定为 `$$?$$`。
    pub placeholder: String,
    pub source_image_ref: String,
    pub reviewed_asset_id: Option<String>,
}

/// outbox 中的一条事件。信封沿用 contracts，依赖按 event_id 表达；
/// seq 是投递游标，由存储层分配。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutboxEvent {
    pub seq: i64,
    pub envelope: EventEnvelope,
    pub depends_on: Vec<String>,
    pub acked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// 已校对公式资产记录。未校对资产不入库，因此查询天然只返回真值。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FormulaAssetRecord {
    pub school_id: SchoolId,
    pub asset: FormulaAsset,
    pub reviewed_at: DateTime<Utc>,
}

/// L3 密文记录。明文不落库、不进事件、不进搜索索引。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct L3SecretRecord {
    pub school_id: SchoolId,
    pub stable_id: StableId,
    pub key_id: String,
    /// nonce(12) || AES-256-GCM 密文 || tag(16)
    pub ciphertext: Vec<u8>,
    pub created_at: DateTime<Utc>,
}

/// append-only 审计条目。payload 只放哈希，不放正文。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditRecord {
    pub audit_id: String,
    pub school_id: SchoolId,
    pub actor: ActorId,
    pub action: String,
    pub subject: String,
    pub payload_hash: String,
    pub created_at: DateTime<Utc>,
}

/// 双人复核决定。同一 operation 需要两个不同 reviewer 同意。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDecision {
    pub operation_id: String,
    pub school_id: SchoolId,
    pub reviewer: ActorId,
    pub approved: bool,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PaperTaskStatus {
    Pending,
    Running,
    Completed,
    Cancelled,
    Failed,
}

/// 异步组卷任务。取消后 plan 清空、中间状态清理，错误码沿用稳定 E_ITEM_*。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PaperTask {
    pub task_id: String,
    pub school_id: SchoolId,
    pub status: PaperTaskStatus,
    pub progress: u8,
    pub plan: Option<PaperPlan>,
    pub error_code: Option<String>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// 组卷手动微调操作。tag=op 便于跨端 wire 保持一致。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RefineOp {
    Lock {
        stable_id: StableId,
        locked: bool,
    },
    Swap {
        stable_id: StableId,
        replacement: StableId,
    },
    Reroll {
        stable_id: StableId,
        seed: u64,
    },
    Reorder {
        order: Vec<StableId>,
    },
    Rescore {
        stable_id: StableId,
        score: i32,
    },
}

/// CTT 质量分公式：正确率 0.45 + 区分度 0.35 + 使用新颖度 0.20，截断到 0..1。
/// 读取侧（组卷候选 `collect_candidates`）与统计查询 API 共用同一公式。
pub fn compute_quality_score(correct_rate: f64, discrimination: f64, used_count: i32) -> f64 {
    let used = used_count.max(0) as f64;
    (0.45 * correct_rate + 0.35 * discrimination + 0.20 * (1.0 - (used / 100.0).min(1.0)))
        .clamp(0.0, 1.0)
}

/// 一次阅卷回流产生的单题统计输入（`used_count` 为本次增量人次）。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemStatEntry {
    pub stable_id: StableId,
    pub correct_rate: f64,
    pub discrimination: f64,
    pub used_count: i32,
    pub minutes: i32,
}

impl ItemStatEntry {
    /// 参数边界校验：比例在 0..1 且有限，增量非负。
    pub fn is_valid(&self) -> bool {
        !self.stable_id.trim().is_empty()
            && self.correct_rate.is_finite()
            && (0.0..=1.0).contains(&self.correct_rate)
            && self.discrimination.is_finite()
            && (0.0..=1.0).contains(&self.discrimination)
            && self.used_count >= 0
            && self.minutes >= 0
    }
}

/// 持久化的题目统计与派生质量分。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemStatRecord {
    pub school_id: SchoolId,
    pub stable_id: StableId,
    pub used_count: i32,
    pub minutes: i32,
    pub correct_rate: f64,
    pub discrimination: f64,
    pub quality_score: f64,
    pub updated_at: DateTime<Utc>,
}
