//! sharing 服务端独立部署入口。
//! 组装逻辑已抽到 `item_api` 库，网关可复用；本二进制只负责读取配置 + 监听。
//! 环境变量：SHARING_BIND / SHARING_DATABASE_URL / SHARING_ID_JWKS_URL /
//! SHARING_ID_ISSUER / SHARING_AUDIENCE / SHARING_ID_BASE_URL / SHARING_ID_SERVICE_TOKEN /
//! SHARING_L3_KEY_B64 / SHARING_L3_KEY_ID（后者必填，缺失即拒绝启动）。

use item_api::{build_router, Config};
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
    let app = build_router(&Config::from_env()?).await?;
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    info!(%bind, "sharing server listening");
    axum::serve(listener, app).await?;
    Ok(())
}
