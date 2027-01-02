//! sharing 题库服务端的可复用库部分。
//!
//! `main.rs` 只负责读环境变量并调用 [`build_state`] + [`router`]；
//! 网关仓库可直接依赖本 crate，在进程内组装题库模块（路由前缀天然隔离）。
//! 所有状态构造逻辑集中在这里，避免网关与二进制各写一份导致行为漂移。

pub mod auth;
pub mod error;
pub mod routes;
pub mod state;
pub mod task_queue;

use std::sync::Arc;

use auth::{IdRevocationChecker, JwksVerifier};
use axum::Router;
use item_core::{AuditService, EventService, ItemService, L3Service, PaperService, ReviewService};
use item_crypto::Aes256GcmCipher;
use item_storage_pg::{PgStore, UuidIds};
use state::{AppState, SystemClock};
use task_queue::PaperTaskQueue;

pub use error::{ApiError, ApiResult};
pub use routes::router;

/// 题库模块运行配置。与环境变量一一对应，网关可直接构造。
#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub jwks_url: String,
    pub issuer: String,
    pub audience: String,
    pub id_base_url: String,
    pub service_token: Option<String>,
    pub l3_key_b64: String,
    pub l3_key_id: String,
}

impl Config {
    /// 从 `SHARING_*` 环境变量读取；L3 密钥缺失即报错（不静默生成临时密钥）。
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            database_url: std::env::var("SHARING_DATABASE_URL")
                .unwrap_or_else(|_| "postgres://sharing:sharing@127.0.0.1:5432/sharing".to_owned()),
            jwks_url: std::env::var("SHARING_ID_JWKS_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8080/.well-known/jwks.json".to_owned()),
            issuer: std::env::var("SHARING_ID_ISSUER")
                .unwrap_or_else(|_| "drafftink-id".to_owned()),
            audience: std::env::var("SHARING_AUDIENCE").unwrap_or_else(|_| "sharing".to_owned()),
            id_base_url: std::env::var("SHARING_ID_BASE_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8080".to_owned()),
            service_token: std::env::var("SHARING_ID_SERVICE_TOKEN").ok(),
            l3_key_b64: std::env::var("SHARING_L3_KEY_B64")?,
            l3_key_id: std::env::var("SHARING_L3_KEY_ID").unwrap_or_else(|_| "l3-key-1".to_owned()),
        })
    }
}

/// 按配置组装题库模块状态，并预热 JWKS（身份服务暂不可用时仅告警，按需重试）。
pub async fn build_state(config: &Config) -> Result<AppState, Box<dyn std::error::Error>> {
    let store = Arc::new(PgStore::connect_lazy(&config.database_url)?);
    let items = Arc::new(ItemService::new(
        store.clone(),
        store.clone(),
        store.clone(),
        Arc::new(SystemClock),
        Arc::new(UuidIds),
    ));
    let papers = Arc::new(PaperService::new(
        store.clone(),
        store.clone(),
        Arc::new(UuidIds),
        Arc::new(SystemClock),
    ));
    let tasks = Arc::new(PaperTaskQueue::new(papers.clone(), store.clone()));
    let events = Arc::new(EventService::new(
        store.clone(),
        Arc::new(SystemClock),
        Arc::new(UuidIds),
    ));
    let cipher = Arc::new(Aes256GcmCipher::from_base64(
        &config.l3_key_b64,
        config.l3_key_id.clone(),
    )?);
    let l3 = Arc::new(L3Service::new(cipher, store.clone(), Arc::new(SystemClock)));
    let audit = Arc::new(AuditService::new(
        store.clone(),
        Arc::new(SystemClock),
        Arc::new(UuidIds),
    ));
    let review = Arc::new(ReviewService::new(store.clone(), Arc::new(SystemClock)));
    let verifier = Arc::new(JwksVerifier::new(
        config.jwks_url.clone(),
        config.issuer.clone(),
        config.audience.clone(),
    ));
    let id_checker = Arc::new(IdRevocationChecker::new(
        config.id_base_url.clone(),
        config.service_token.clone(),
    ));

    if let Err(err) = verifier.refresh().await {
        tracing::warn!(error = %err, "身份服务暂不可用，将按需重试");
    }

    Ok(AppState {
        store,
        items,
        papers,
        tasks,
        events,
        l3,
        audit,
        review,
        auth: verifier,
        revocations: id_checker.clone(),
        id_issuer: id_checker,
    })
}

/// 网关聚合用：不注册 `/health`，由网关统一提供。
pub async fn build_router_for_gateway(
    config: &Config,
) -> Result<Router, Box<dyn std::error::Error>> {
    Ok(routes::router_no_health(build_state(config).await?))
}

/// 一步构造题库 Router（独立二进制用）。
pub async fn build_router(config: &Config) -> Result<Router, Box<dyn std::error::Error>> {
    Ok(router(build_state(config).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    fn test_state() -> AppState {
        let store = Arc::new(
            PgStore::connect_lazy("postgres://sharing:sharing@127.0.0.1:1/sharing").unwrap(),
        );
        let items = Arc::new(ItemService::new(
            store.clone(),
            store.clone(),
            store.clone(),
            Arc::new(SystemClock),
            Arc::new(UuidIds),
        ));
        let papers = Arc::new(PaperService::new(
            store.clone(),
            store.clone(),
            Arc::new(UuidIds),
            Arc::new(SystemClock),
        ));
        let tasks = Arc::new(PaperTaskQueue::new(papers.clone(), store.clone()));
        let events = Arc::new(EventService::new(
            store.clone(),
            Arc::new(SystemClock),
            Arc::new(UuidIds),
        ));
        let cipher = Arc::new(Aes256GcmCipher::new([9u8; 32], "l3-test"));
        let l3 = Arc::new(L3Service::new(cipher, store.clone(), Arc::new(SystemClock)));
        let audit = Arc::new(AuditService::new(
            store.clone(),
            Arc::new(SystemClock),
            Arc::new(UuidIds),
        ));
        let review = Arc::new(ReviewService::new(store.clone(), Arc::new(SystemClock)));
        let auth = Arc::new(JwksVerifier::new(
            "http://127.0.0.1:1/.well-known/jwks.json",
            "drafftink-id",
            "sharing",
        ));
        let id_checker = Arc::new(IdRevocationChecker::new("http://127.0.0.1:1", None));
        AppState {
            store,
            items,
            papers,
            tasks,
            events,
            l3,
            audit,
            review,
            auth,
            revocations: id_checker.clone(),
            id_issuer: id_checker,
        }
    }

    #[tokio::test]
    async fn health_endpoint_is_public() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn protected_endpoint_denies_missing_token() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/repos?schoolId=school-1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn paper_card_denies_capability_without_service_token() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/papers/by-ref?paperId=p1&commit=c1&sid=s1")
                    .header("authorization", "Bearer invalid-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn export_snapshot_denies_missing_token() {
        let app = router(test_state());
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/papers/p1/export?schoolId=school-1&format=snapshot")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn item_ingest_endpoints_deny_missing_token() {
        let app = router(test_state());
        let cases = [
            (
                "POST",
                "/api/repos/math-g7/items",
                r#"{"schoolId":"school-1","branch":"main","content":{"stem":"1+1=","answer":"2"}}"#,
            ),
            (
                "POST",
                "/api/repos/math-g7/items/import",
                r#"{"schoolId":"school-1","branch":"main","items":[]}"#,
            ),
            ("GET", "/api/items/i1?schoolId=school-1&repoId=math-g7", ""),
            (
                "POST",
                "/api/papers/preview",
                r#"{"blueprint":{"schoolId":"school-1","repoId":"math-g7","refName":"main","totalScore":100,"maxMinutes":120,"seed":1},"plan":{"items":[],"coverage":{"knowledgeHits":{},"difficultyHits":{},"typeHits":{},"totalScore":0,"estimatedMinutes":0},"seed":1,"fitness":0.0}}"#,
            ),
            (
                "GET",
                "/api/repos/math-g7/candidates?schoolId=school-1",
                "",
            ),
            (
                "POST",
                "/api/papers/diagnose",
                r#"{"schoolId":"school-1","repoId":"math-g7","refName":"main","totalScore":100,"maxMinutes":120,"seed":1}"#,
            ),
            ("GET", "/api/stats/export?schoolId=school-1&repoId=math-g7", ""),
            ("GET", "/api/formula/assets?schoolId=school-1", ""),
            (
                "POST",
                "/api/formula/slots",
                r#"{"text":"$$?$$","sourceImageRef":"minio://img/a.png"}"#,
            ),
        ];
        for (method, uri, body) in cases {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .header("content-type", "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {uri}");
        }
    }
}
