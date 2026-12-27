//! 统一身份验签：实现收敛在共享组件 `drafftink-id-client`（全产品线唯一验签口径），
//! 本模块只做再导出，路由与状态层的引用点保持不变。
//!
//! 错误码适配见 [`crate::error`]：验签失败统一映射到题库稳定错误码——
//! access token 问题归 `unauthorized`，卡券问题归 `capability_expired`，均映射 HTTP 403。

pub use drafftink_id_client::{
    DenyAllRevocations, IdRevocationChecker, JwksVerifier, RevocationChecker,
};
