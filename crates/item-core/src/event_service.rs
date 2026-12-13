//! 事件发布与 outbox 编排。事件正文只放 ID / 哈希，时间由 Clock 注入。
//! 重复 event_id 幂等追加；消费端按 event_id 确认，依赖未确认的事件暂存。

use std::sync::Arc;

use drafftink_contracts::{Actor, EventEnvelope, EventPayload, SCHEMA_VERSION};
use item_ports::{Clock, IdGenerator, ItemError, OutboxEvent, OutboxStore, SchoolId};

pub struct EventService<O, C, I>
where
    O: OutboxStore,
    C: Clock,
    I: IdGenerator,
{
    store: Arc<O>,
    clock: Arc<C>,
    ids: Arc<I>,
}

impl<O, C, I> EventService<O, C, I>
where
    O: OutboxStore,
    C: Clock,
    I: IdGenerator,
{
    pub fn new(store: Arc<O>, clock: Arc<C>, ids: Arc<I>) -> Self {
        Self { store, clock, ids }
    }

    /// L3 字段与公式全文绝不进事件正文。按 JSON 键检查，
    /// 避免把合法的 `grade.updated` topic 字符串误判为成绩字段。
    fn assert_redacted(envelope: &EventEnvelope) -> Result<(), ItemError> {
        const FORBIDDEN: [&str; 8] = [
            "grade", "score", "analysis", "stem", "latex", "password", "secret", "token",
        ];
        fn has_forbidden_keys(value: &serde_json::Value) -> bool {
            match value {
                serde_json::Value::Object(map) => map.iter().any(|(key, child)| {
                    FORBIDDEN.contains(&key.as_str()) || has_forbidden_keys(child)
                }),
                serde_json::Value::Array(items) => items.iter().any(has_forbidden_keys),
                _ => false,
            }
        }
        let payload = serde_json::to_value(&envelope.payload).map_err(|_| ItemError::Internal)?;
        if has_forbidden_keys(&payload) {
            return Err(ItemError::InvalidArgument);
        }
        Ok(())
    }

    pub async fn publish(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        payload: EventPayload,
        depends_on: Vec<String>,
    ) -> Result<EventEnvelope, ItemError> {
        if !actor.scope.allows_school(school_id) {
            return Err(ItemError::ScopeDenied);
        }
        let now = self.clock.now();
        let envelope = EventEnvelope {
            event_id: self.ids.new_id(),
            schema_version: SCHEMA_VERSION,
            occurred_at: now,
            actor: actor.clone(),
            payload,
            causes: vec![],};
        envelope.validate().map_err(ItemError::from)?;
        Self::assert_redacted(&envelope)?;
        self.store
            .append(
                school_id,
                &OutboxEvent {
                    seq: 0, // 由存储层分配
                    envelope: envelope.clone(),
                    depends_on,
                    acked_at: None,
                    created_at: now,
                },
            )
            .await?;
        Ok(envelope)
    }

    pub async fn list_pending(
        &self,
        school_id: &SchoolId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<OutboxEvent>, ItemError> {
        self.store.list_pending(school_id, after_seq, limit).await
    }

    /// 首次确认 true，重复确认 false。
    pub async fn ack(&self, school_id: &SchoolId, event_id: &str) -> Result<bool, ItemError> {
        self.store.ack(school_id, event_id).await
    }
}
