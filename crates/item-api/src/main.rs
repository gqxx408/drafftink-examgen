//! sharing 服务端入口：Rust + axum + Tokio。
//! 环境变量：SHARING_BIND / SHARING_DATABASE_URL / SHARING_ID_JWKS_URL /
//! SHARING_ID_ISSUER / SHARING_AUDIENCE / SHARING_ID_BASE_URL / SHARING_ID_SERVICE_TOKEN /
//! SHARING_L3_KEY_B64 / SHARING_L3_KEY_ID（后者必填，缺失即拒绝启动）。
//! 注意：drafftink-id 的 ID_ALLOWED_AUDIENCES 必须包含 sharing，卡券才能签发给本产品。

mod auth;
mod error;
mod routes;
mod state;
mod task_queue;

use std::sync::Arc;

use auth::{IdRevocationChecker, JwksVerifier};
use item_core::{AuditService, EventService, ItemService, L3Service, PaperService, ReviewService};
use item_crypto::Aes256GcmCipher;
use item_storage_pg::{PgStore, UuidIds};
use state::{AppState, SystemClock};
use task_queue::PaperTaskQueue;
use tracing::info;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let bind = std::env::var("SHARING_BIND").unwrap_or_else(|_| "127.0.0.1:8081".to_owned());
    let database_url = std::env::var("SHARING_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://sharing:sharing@127.0.0.1:5432/sharing".to_owned());
    let jwks_url = std::env::var("SHARING_ID_JWKS_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:8080/.well-known/jwks.json".to_owned());
    let issuer = std::env::var("SHARING_ID_ISSUER").unwrap_or_else(|_| "drafftink-id".to_owned());
    let audience = std::env::var("SHARING_AUDIENCE").unwrap_or_else(|_| "sharing".to_owned());
    let id_base_url =
        std::env::var("SHARING_ID_BASE_URL").unwrap_or_else(|_| "http://127.0.0.1:8080".to_owned());
    let service_token = std::env::var("SHARING_ID_SERVICE_TOKEN").ok();
    // L3 密钥必须由运维注入；缺失时拒绝启动，避免生成临时密钥后静默丢失密文可读性。
    let l3_key_b64 = std::env::var("SHARING_L3_KEY_B64")?;
    let l3_key_id = std::env::var("SHARING_L3_KEY_ID").unwrap_or_else(|_| "l3-key-1".to_owned());

    let store = Arc::new(PgStore::connect_lazy(&database_url)?);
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
    let tasks = Arc::new(PaperTaskQueue::new(papers.clone()));
    let events = Arc::new(EventService::new(
        store.clone(),
        Arc::new(SystemClock),
        Arc::new(UuidIds),
    ));
    let cipher = Arc::new(Aes256GcmCipher::from_base64(&l3_key_b64, l3_key_id)?);
    let l3 = Arc::new(L3Service::new(cipher, store.clone(), Arc::new(SystemClock)));
    let audit = Arc::new(AuditService::new(
        store.clone(),
        Arc::new(SystemClock),
        Arc::new(UuidIds),
    ));
    let review = Arc::new(ReviewService::new(store.clone(), Arc::new(SystemClock)));
    let verifier = Arc::new(JwksVerifier::new(jwks_url, issuer, audience));
    let id_checker = Arc::new(IdRevocationChecker::new(id_base_url, service_token));

    // 启动时预热 JWKS；身份服务暂不可用时仍可启动，首次请求会重试。
    if let Err(err) = verifier.refresh().await {
        tracing::warn!(code = err.code(), "身份服务暂不可用，将按需重试");
    }

    let app = routes::router(AppState {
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
    });
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    info!(%bind, "sharing server listening");
    axum::serve(listener, app).await?;
    Ok(())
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
        let tasks = Arc::new(PaperTaskQueue::new(papers.clone()));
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
        let app = routes::router(test_state());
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
        let app = routes::router(test_state());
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
        let app = routes::router(test_state());
        // 卡券验签先失败（本地 JWKS 不可达），不会走到数据库。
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
}
