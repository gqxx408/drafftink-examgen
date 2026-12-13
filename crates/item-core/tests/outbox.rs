//! M4：outbox 幂等、因果暂存与事件正文脱敏（内存适配器，零外部服务）。

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use drafftink_contracts::{Actor, ActorRole, EventEnvelope, EventPayload, Scope};
use item_core::EventService;
use item_ports::{Clock, IdGenerator, ItemError, OutboxEvent, OutboxStore, SchoolId};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 12, 0, 0).unwrap()
}

#[derive(Default)]
struct MemoryOutbox(Mutex<Vec<OutboxEvent>>);

#[async_trait]
impl OutboxStore for MemoryOutbox {
    async fn append(&self, school_id: &SchoolId, event: &OutboxEvent) -> Result<(), ItemError> {
        let mut events = self.0.lock().unwrap();
        if events
            .iter()
            .any(|existing| existing.envelope.event_id == event.envelope.event_id)
        {
            return Ok(());
        }
        if !event.envelope.actor.scope.allows_school(school_id) {
            return Err(ItemError::ScopeDenied);
        }
        let mut stored = event.clone();
        stored.seq = events.len() as i64 + 1;
        events.push(stored);
        Ok(())
    }

    async fn list_pending(
        &self,
        school_id: &SchoolId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<OutboxEvent>, ItemError> {
        let events = self.0.lock().unwrap();
        Ok(events
            .iter()
            .filter(|event| {
                event.envelope.payload.school_id() == school_id
                    && event.seq > after_seq
                    && event.acked_at.is_none()
                    && event.depends_on.iter().all(|dependency| {
                        events.iter().any(|other| {
                            other.envelope.event_id == *dependency && other.acked_at.is_some()
                        })
                    })
            })
            .take(limit)
            .cloned()
            .collect())
    }

    async fn ack(&self, school_id: &SchoolId, event_id: &str) -> Result<bool, ItemError> {
        let mut events = self.0.lock().unwrap();
        let Some(event) = events
            .iter_mut()
            .find(|event| event.envelope.event_id == event_id)
        else {
            return Ok(false);
        };
        if event.envelope.payload.school_id() != school_id || event.acked_at.is_some() {
            return Ok(false);
        }
        event.acked_at = Some(now());
        Ok(true)
    }
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        now()
    }
}

struct CountingIds(Mutex<u64>);
impl IdGenerator for CountingIds {
    fn new_id(&self) -> String {
        let mut value = self.0.lock().unwrap();
        *value += 1;
        format!("evt-{value}")
    }
}

type Service = EventService<MemoryOutbox, FixedClock, CountingIds>;

fn actor() -> Actor {
    Actor::new("teacher-1", ActorRole::Teacher, Scope::new("school-1"))
}

fn service() -> (Arc<MemoryOutbox>, Service) {
    let store = Arc::new(MemoryOutbox::default());
    let events = EventService::new(
        store.clone(),
        Arc::new(FixedClock),
        Arc::new(CountingIds(Mutex::new(0))),
    );
    (store, events)
}

fn paper_payload() -> EventPayload {
    EventPayload::PaperPublished {
        school_id: "school-1".to_owned(),
        paper_id: "paper-1".to_owned(),
        commit: "commit-1".to_owned(),
        doc_hash: Some("hash-1".to_owned()),
    }
}

#[tokio::test]
async fn published_event_is_redacted_and_cursor_works() {
    let (_, events) = service();
    let envelope = events
        .publish(
            &actor(),
            &"school-1".to_owned(),
            paper_payload(),
            Vec::new(),
        )
        .await
        .unwrap();
    assert_eq!(envelope.event_id, "evt-1");
    assert_eq!(envelope.topic(), "paper.published");

    let pending = events
        .list_pending(&"school-1".to_owned(), 0, 10)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);

    let json = serde_json::to_string(&envelope)
        .unwrap()
        .to_ascii_lowercase();
    assert!(json.contains("hash-1"));
    for forbidden in ["grade", "score", "analysis", "stem", "latex", "password"] {
        assert!(!json.contains(forbidden), "事件正文泄漏: {forbidden}");
    }

    assert!(events
        .list_pending(&"school-1".to_owned(), pending[0].seq, 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn causal_dependency_stages_until_ack() {
    let (_, events) = service();
    events
        .publish(
            &actor(),
            &"school-1".to_owned(),
            paper_payload(),
            Vec::new(),
        )
        .await
        .unwrap();
    events
        .publish(
            &actor(),
            &"school-1".to_owned(),
            EventPayload::GradeUpdated {
                school_id: "school-1".to_owned(),
                class_id: "class-1".to_owned(),
                subject_id: "math".to_owned(),
                record_id: "record-1".to_owned(),
            },
            vec!["evt-1".to_owned()],
        )
        .await
        .unwrap();

    let school = "school-1".to_owned();
    let pending = events.list_pending(&school, 0, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].envelope.event_id, "evt-1");

    assert!(events.ack(&school, "evt-1").await.unwrap());
    let pending = events.list_pending(&school, 0, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].envelope.event_id, "evt-2");

    assert!(events.ack(&school, "evt-2").await.unwrap());
    assert!(
        !events.ack(&school, "evt-2").await.unwrap(),
        "重复确认必须幂等"
    );
    assert!(events
        .list_pending(&school, 0, 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn duplicate_append_is_idempotent() {
    let (store, _) = service();
    let envelope = EventEnvelope {
        event_id: "evt-fixed".to_owned(),
        schema_version: 1,
        occurred_at: now(),
        actor: actor(),
        payload: paper_payload(),
        causes: vec![],};
    let event = OutboxEvent {
        seq: 0,
        envelope: envelope.clone(),
        depends_on: Vec::new(),
        acked_at: None,
        created_at: now(),
    };
    store.append(&"school-1".to_owned(), &event).await.unwrap();
    store.append(&"school-1".to_owned(), &event).await.unwrap();
    let pending = store
        .list_pending(&"school-1".to_owned(), 0, 10)
        .await
        .unwrap();
    assert_eq!(pending.len(), 1);
}

#[tokio::test]
async fn cross_tenant_event_is_rejected() {
    let (_, events) = service();
    let payload = EventPayload::PaperPublished {
        school_id: "school-2".to_owned(),
        paper_id: "paper-1".to_owned(),
        commit: "c".to_owned(),
        doc_hash: None,
    };
    assert_eq!(
        events
            .publish(&actor(), &"school-1".to_owned(), payload, Vec::new())
            .await
            .unwrap_err(),
        ItemError::ScopeDenied
    );
}
