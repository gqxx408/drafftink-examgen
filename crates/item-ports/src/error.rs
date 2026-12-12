//! 题库域稳定错误码。程序按 `code()` 分支，消息只给人看且不含密钥 / 凭据 / 连接串。
//! 变体与码字符串只增不改，前端与跨产品调用方按码 switch。

use drafftink_contracts::{ContractError, ErrorPayload};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ItemError {
    #[error("E_ITEM_INVALID_ARGUMENT: 参数无效")]
    InvalidArgument,
    #[error("E_ITEM_NOT_FOUND: 资源不存在")]
    NotFound,
    #[error("E_ITEM_BRANCH_PROTECTED: 受保护分支禁止直推")]
    BranchProtected,
    #[error("E_ITEM_CONFLICT_UNRESOLVED: 合并冲突未解决")]
    ConflictUnresolved,
    #[error("E_ITEM_BLUEPRINT_INFEASIBLE: 组卷蓝图无解")]
    BlueprintInfeasible,
    #[error("E_ITEM_FORMULA_UNREVIEWED: 公式资产未经人工校对")]
    FormulaUnreviewed,
    #[error("E_ITEM_CAPABILITY_EXPIRED: 能力卡券无效或已过期")]
    CapabilityExpired,
    #[error("E_ITEM_EVENT_SEQUENCE_STALE: 事件序号过旧")]
    EventSequenceStale,
    #[error("E_ITEM_SCOPE_DENIED: 数据域不匹配")]
    ScopeDenied,
    #[error("E_ITEM_UNAUTHORIZED: 身份未通过校验")]
    Unauthorized,
    #[error("E_ITEM_CANCELLED: 任务已取消")]
    Cancelled,
    #[error("E_ITEM_STORAGE: 存储层故障")]
    Storage,
    #[error("E_ITEM_INTERNAL: 内部错误")]
    Internal,
}

impl ItemError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidArgument => "E_ITEM_INVALID_ARGUMENT",
            Self::NotFound => "E_ITEM_NOT_FOUND",
            Self::BranchProtected => "E_ITEM_BRANCH_PROTECTED",
            Self::ConflictUnresolved => "E_ITEM_CONFLICT_UNRESOLVED",
            Self::BlueprintInfeasible => "E_ITEM_BLUEPRINT_INFEASIBLE",
            Self::FormulaUnreviewed => "E_ITEM_FORMULA_UNREVIEWED",
            Self::CapabilityExpired => "E_ITEM_CAPABILITY_EXPIRED",
            Self::EventSequenceStale => "E_ITEM_EVENT_SEQUENCE_STALE",
            Self::ScopeDenied => "E_ITEM_SCOPE_DENIED",
            Self::Unauthorized => "E_ITEM_UNAUTHORIZED",
            Self::Cancelled => "E_ITEM_CANCELLED",
            Self::Storage => "E_ITEM_STORAGE",
            Self::Internal => "E_ITEM_INTERNAL",
        }
    }

    pub fn payload(&self) -> ErrorPayload {
        ErrorPayload {
            code: self.code().to_owned(),
            message: self.to_string(),
        }
    }
}

impl From<ContractError> for ItemError {
    fn from(value: ContractError) -> Self {
        match value {
            ContractError::ScopeDenied => Self::ScopeDenied,
            ContractError::CapabilityExpired => Self::CapabilityExpired,
            ContractError::Expired
            | ContractError::AudienceMismatch
            | ContractError::IssuerMismatch => Self::Unauthorized,
            // 未知契约码（含 contracts 未来新增变体）一律按默认拒绝处理。
            _ => Self::InvalidArgument,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_stable() {
        let all = [
            ItemError::InvalidArgument,
            ItemError::NotFound,
            ItemError::BranchProtected,
            ItemError::ConflictUnresolved,
            ItemError::BlueprintInfeasible,
            ItemError::FormulaUnreviewed,
            ItemError::CapabilityExpired,
            ItemError::EventSequenceStale,
            ItemError::ScopeDenied,
            ItemError::Unauthorized,
            ItemError::Cancelled,
            ItemError::Storage,
            ItemError::Internal,
        ];
        let n = all.len();
        let mut codes: Vec<&str> = all.iter().map(ItemError::code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(n, codes.len(), "错误码重复: {codes:?}");
    }

    #[test]
    fn message_never_leaks_secrets() {
        for err in [
            ItemError::Storage,
            ItemError::Unauthorized,
            ItemError::CapabilityExpired,
        ] {
            let payload = err.payload();
            let lower = payload.message.to_ascii_lowercase();
            assert!(!lower.contains("token"));
            assert!(!lower.contains("password"));
            assert!(!lower.contains("secret"));
        }
    }
}
