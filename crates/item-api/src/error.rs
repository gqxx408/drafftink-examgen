//! HTTP 层只做状态映射；响应体沿用 contracts 的 ErrorPayload（稳定码 + 人读消息）。

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use item_ports::ItemError;

pub struct ApiError(pub ItemError);

pub type ApiResult<T> = Result<T, ApiError>;

impl From<ItemError> for ApiError {
    fn from(value: ItemError) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            ItemError::InvalidArgument => StatusCode::BAD_REQUEST,
            ItemError::NotFound => StatusCode::NOT_FOUND,
            ItemError::ScopeDenied | ItemError::Unauthorized => StatusCode::FORBIDDEN,
            ItemError::CapabilityExpired => StatusCode::FORBIDDEN,
            ItemError::BranchProtected
            | ItemError::ConflictUnresolved
            | ItemError::EventSequenceStale
            | ItemError::Cancelled => StatusCode::CONFLICT,
            ItemError::BlueprintInfeasible | ItemError::FormulaUnreviewed => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            ItemError::Storage | ItemError::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            // 未来新增错误码一律按服务端错误保守处理。
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, Json(self.0.payload())).into_response()
    }
}
