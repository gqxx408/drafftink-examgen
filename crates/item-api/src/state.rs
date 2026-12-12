//! 组装层状态：唯一允许同时依赖具体 adapter 与业务编排的地方。

use std::sync::Arc;

use chrono::{DateTime, Utc};
use item_core::{AuditService, EventService, ItemService, L3Service, PaperService, ReviewService};
use item_crypto::Aes256GcmCipher;
use item_ports::Clock;
use item_storage_pg::{PgStore, UuidIds};

use crate::auth::{IdRevocationChecker, JwksVerifier, RevocationChecker};
use crate::task_queue::{ApiPaperService, PaperTaskQueue};

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<PgStore>,
    pub items: Arc<ItemService<PgStore, PgStore, PgStore, SystemClock, UuidIds>>,
    pub papers: Arc<PaperService<PgStore, PgStore, UuidIds, SystemClock>>,
    pub tasks: Arc<PaperTaskQueue<ApiPaperService>>,
    pub events: Arc<EventService<PgStore, SystemClock, UuidIds>>,
    pub l3: Arc<L3Service<Aes256GcmCipher, PgStore, SystemClock>>,
    pub audit: Arc<AuditService<PgStore, SystemClock, UuidIds>>,
    pub review: Arc<ReviewService<PgStore, SystemClock>>,
    pub auth: Arc<JwksVerifier>,
    /// 撤销状态以身份源为准，Arc<dyn> 便于测试替换。
    pub revocations: Arc<dyn RevocationChecker>,
    /// 同一身份源客户端也用于代理签发票据。
    pub id_issuer: Arc<IdRevocationChecker>,
}
