//! # item-ports
//!
//! 题库与组卷产品的零 I/O 端口层：跨端 DTO、稳定错误码与 trait。
//! 复用 `drafftink-contracts` 的身份、事件与错误载荷，不重复定义 wire 结构。

pub mod dto;
pub mod error;
pub mod traits;

pub use dto::*;
pub use error::ItemError;
// 身份 ID 的 wire 类型统一来自 contracts，避免各产品重复定义。
pub use drafftink_contracts::{ActorId, SchoolId};
pub use traits::{
    AuditStore, CandidateSource, CapabilityAuditStore, Clock, FormulaAssetStore, GitStore,
    IdGenerator, ItemQuery, ItemStatsStore, KnowledgeTreeStore, L3Cipher, L3SecretStore, MrStore,
    OutboxStore, PaperStore, PaperTaskStore, RepoStore, ReviewStore,
};
