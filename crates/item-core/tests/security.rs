//! M6：L3 加解密、append-only 审计与双人复核的编排测试（内存适配器）。

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use drafftink_contracts::{Actor, ActorRole, Scope};
use item_core::{AuditService, L3Service, ReviewService, ReviewStatus};
use item_crypto::Aes256GcmCipher;
use item_ports::{
    AuditRecord, AuditStore, Clock, IdGenerator, ItemError, L3SecretRecord, L3SecretStore,
    ReviewDecision, ReviewStore, SchoolId,
};
use serde_json::json;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 12, 0, 0).unwrap()
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        now()
    }
}

struct CountingIds(Mutex<u64>);
impl CountingIds {
    fn new() -> Self {
        Self(Mutex::new(0))
    }
}
impl IdGenerator for CountingIds {
    fn new_id(&self) -> String {
        let mut value = self.0.lock().unwrap();
        *value += 1;
        format!("audit-{value}")
    }
}

fn actor(id: &str, role: ActorRole, school: &str) -> Actor {
    Actor::new(id, role, Scope::new(school))
}

#[derive(Default)]
struct MemorySecrets {
    records: Mutex<Vec<L3SecretRecord>>,
}

#[async_trait]
impl L3SecretStore for MemorySecrets {
    async fn put_secret(&self, record: &L3SecretRecord) -> Result<(), ItemError> {
        let mut records = self.records.lock().unwrap();
        records.retain(|existing| {
            !(existing.school_id == record.school_id && existing.stable_id == record.stable_id)
        });
        records.push(record.clone());
        Ok(())
    }

    async fn get_secret(
        &self,
        school_id: &SchoolId,
        stable_id: &item_ports::StableId,
    ) -> Result<Option<L3SecretRecord>, ItemError> {
        Ok(self
            .records
            .lock()
            .unwrap()
            .iter()
            .find(|record| record.school_id == *school_id && record.stable_id == *stable_id)
            .cloned())
    }
}

#[derive(Default)]
struct MemoryAudit(Mutex<Vec<AuditRecord>>);

#[async_trait]
impl AuditStore for MemoryAudit {
    async fn append(&self, record: &AuditRecord) -> Result<(), ItemError> {
        self.0.lock().unwrap().push(record.clone());
        Ok(())
    }

    async fn list(
        &self,
        school_id: &SchoolId,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AuditRecord>, ItemError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|record| {
                record.school_id == *school_id
                    && after.is_none_or(|cursor| record.audit_id.as_str() > cursor)
            })
            .take(limit)
            .cloned()
            .collect())
    }
}

#[derive(Default)]
struct MemoryReviews(Mutex<Vec<ReviewDecision>>);

#[async_trait]
impl ReviewStore for MemoryReviews {
    async fn record_decision(&self, decision: &ReviewDecision) -> Result<(), ItemError> {
        let mut decisions = self.0.lock().unwrap();
        decisions.retain(|existing| {
            !(existing.operation_id == decision.operation_id
                && existing.reviewer == decision.reviewer)
        });
        decisions.push(decision.clone());
        Ok(())
    }

    async fn list_decisions(
        &self,
        school_id: &SchoolId,
        operation_id: &str,
    ) -> Result<Vec<ReviewDecision>, ItemError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|decision| {
                decision.school_id == *school_id && decision.operation_id == operation_id
            })
            .cloned()
            .collect())
    }
}

type L3 = L3Service<Aes256GcmCipher, MemorySecrets, FixedClock>;
type Audit = AuditService<MemoryAudit, FixedClock, CountingIds>;
type Review = ReviewService<MemoryReviews, FixedClock>;

fn l3_service(key_id: &str) -> (Arc<MemorySecrets>, L3) {
    let store = Arc::new(MemorySecrets::default());
    let cipher = Arc::new(Aes256GcmCipher::new([5u8; 32], key_id));
    let service = L3Service::new(cipher, store.clone(), Arc::new(FixedClock));
    (store, service)
}

#[tokio::test]
async fn l3_secret_is_sealed_with_aad_and_key_id() {
    let (store, service) = l3_service("l3-key-1");
    let school = "school-1".to_owned();
    let stable_id = "item-1".to_owned();
    let value = json!({ "score": 88, "comment": "评语" });

    service
        .store_secret(&school, &stable_id, &value)
        .await
        .unwrap();
    let record = store
        .get_secret(&school, &stable_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.key_id, "l3-key-1");
    assert_eq!(
        service.load_secret(&school, &stable_id).await.unwrap(),
        Some(value)
    );

    // 密文跨上下文重放必须失败。
    let (_other, other_service) = l3_service("l3-key-1");
    assert_ne!(
        other_service
            .load_secret(&"school-2".to_owned(), &stable_id)
            .await
            .unwrap(),
        service.load_secret(&school, &stable_id).await.unwrap()
    );

    // 密钥轮换不能静默降级（同一密文存储，不同 key_id）。
    let rotated = L3Service::new(
        Arc::new(Aes256GcmCipher::new([5u8; 32], "l3-key-2")),
        store,
        Arc::new(FixedClock),
    );
    assert_eq!(
        rotated.load_secret(&school, &stable_id).await.unwrap_err(),
        ItemError::InvalidArgument
    );
}

#[tokio::test]
async fn audit_log_records_hash_only_and_denies_cross_tenant() {
    let store = Arc::new(MemoryAudit::default());
    let service = Audit::new(
        store.clone(),
        Arc::new(FixedClock),
        Arc::new(CountingIds::new()),
    );
    let school = "school-1".to_owned();
    let payload = json!({ "docHash": "hash-1" });
    let record = service
        .record(
            &actor("teacher-1", ActorRole::Teacher, &school),
            &school,
            "paper.publish",
            "paper-1",
            &payload,
        )
        .await
        .unwrap();
    assert_eq!(record.payload_hash.len(), 64);
    assert!(!record.payload_hash.contains("hash-1"), "审计只存哈希");
    assert_eq!(service.list(&school, None, 10).await.unwrap().len(), 1);

    assert_eq!(
        service
            .record(
                &actor("teacher-1", ActorRole::Teacher, "school-2"),
                &school,
                "paper.publish",
                "paper-1",
                &payload,
            )
            .await
            .unwrap_err(),
        ItemError::ScopeDenied
    );
}

#[tokio::test]
async fn dual_review_requires_two_distinct_approvers() {
    let store = Arc::new(MemoryReviews::default());
    let service = Review::new(store, Arc::new(FixedClock));
    let school = "school-1".to_owned();
    let dean = actor("dean-1", ActorRole::Dean, &school);
    let admin = actor("admin-1", ActorRole::SchoolAdmin, &school);

    assert_eq!(
        service
            .decide(&dean, &school, "op-1", true, "同意")
            .await
            .unwrap(),
        ReviewStatus::Pending { approvals: 1 }
    );
    assert_eq!(
        service.status(&school, "op-1").await.unwrap(),
        ReviewStatus::Pending { approvals: 1 }
    );
    assert!(service.require_ready(&school, "op-1").await.is_err());

    // 同一 reviewer 重复决策幂等，不增加人数。
    assert_eq!(
        service
            .decide(&dean, &school, "op-1", true, "再次同意")
            .await
            .unwrap(),
        ReviewStatus::Pending { approvals: 1 }
    );

    assert_eq!(
        service
            .decide(&admin, &school, "op-1", true, "复核通过")
            .await
            .unwrap(),
        ReviewStatus::Ready
    );
    assert!(service.require_ready(&school, "op-1").await.is_ok());

    // 任一反对即阻塞。
    assert_eq!(
        service
            .decide(&admin, &school, "op-2", false, "信息不全")
            .await
            .unwrap(),
        ReviewStatus::Blocked
    );
    assert!(service.require_ready(&school, "op-2").await.is_err());
}
