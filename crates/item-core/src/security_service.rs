//! M6：L3 加密、append-only 审计、双人复核编排。
//! core 只面向 ports traits，具体 crypto / 存储实现由组装层注入。

use std::sync::Arc;

use drafftink_contracts::Actor;
use item_domain::content_hash;
use item_ports::{
    AuditRecord, AuditStore, Clock, IdGenerator, ItemError, L3Cipher, L3SecretRecord,
    L3SecretStore, ReviewDecision, ReviewStore, SchoolId, StableId,
};
use serde_json::Value;

pub struct L3Service<C, S, CLK>
where
    C: L3Cipher,
    S: L3SecretStore,
    CLK: Clock,
{
    cipher: Arc<C>,
    store: Arc<S>,
    clock: Arc<CLK>,
}

impl<C, S, CLK> L3Service<C, S, CLK>
where
    C: L3Cipher,
    S: L3SecretStore,
    CLK: Clock,
{
    pub fn new(cipher: Arc<C>, store: Arc<S>, clock: Arc<CLK>) -> Self {
        Self {
            cipher,
            store,
            clock,
        }
    }

    fn aad(&self, school_id: &SchoolId, stable_id: &StableId) -> Vec<u8> {
        format!("{school_id}|{stable_id}|{}", self.cipher.key_id()).into_bytes()
    }

    pub fn seal(
        &self,
        school_id: &SchoolId,
        stable_id: &StableId,
        value: &Value,
    ) -> Result<L3SecretRecord, ItemError> {
        let plaintext = serde_json::to_vec(value).map_err(|_| ItemError::InvalidArgument)?;
        let ciphertext = self
            .cipher
            .encrypt(&plaintext, &self.aad(school_id, stable_id))?;
        Ok(L3SecretRecord {
            school_id: school_id.clone(),
            stable_id: stable_id.clone(),
            key_id: self.cipher.key_id().to_owned(),
            ciphertext,
            created_at: self.clock.now(),
        })
    }

    pub async fn store_secret(
        &self,
        school_id: &SchoolId,
        stable_id: &StableId,
        value: &Value,
    ) -> Result<(), ItemError> {
        let record = self.seal(school_id, stable_id, value)?;
        self.store.put_secret(&record).await
    }

    /// 密钥 id 不匹配时不尝试解密：密钥轮换需显式重加密流程，不能静默降级。
    pub async fn load_secret(
        &self,
        school_id: &SchoolId,
        stable_id: &StableId,
    ) -> Result<Option<Value>, ItemError> {
        let Some(record) = self.store.get_secret(school_id, stable_id).await? else {
            return Ok(None);
        };
        if record.key_id != self.cipher.key_id() {
            return Err(ItemError::InvalidArgument);
        }
        let plaintext = self
            .cipher
            .decrypt(&record.ciphertext, &self.aad(school_id, stable_id))?;
        serde_json::from_slice(&plaintext)
            .map(Some)
            .map_err(|_| ItemError::InvalidArgument)
    }
}

pub struct AuditService<A, CLK, I>
where
    A: AuditStore,
    CLK: Clock,
    I: IdGenerator,
{
    store: Arc<A>,
    clock: Arc<CLK>,
    ids: Arc<I>,
}

impl<A, CLK, I> AuditService<A, CLK, I>
where
    A: AuditStore,
    CLK: Clock,
    I: IdGenerator,
{
    pub fn new(store: Arc<A>, clock: Arc<CLK>, ids: Arc<I>) -> Self {
        Self { store, clock, ids }
    }

    /// 只记录正文哈希，不记录正文；调用方负责把敏感值先脱敏。
    pub async fn record(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        action: &str,
        subject: &str,
        payload: &Value,
    ) -> Result<AuditRecord, ItemError> {
        if !actor.scope.allows_school(school_id) {
            return Err(ItemError::ScopeDenied);
        }
        let record = AuditRecord {
            audit_id: self.ids.new_id(),
            school_id: school_id.clone(),
            actor: actor.id.clone(),
            action: action.to_owned(),
            subject: subject.to_owned(),
            payload_hash: content_hash(payload),
            created_at: self.clock.now(),
        };
        self.store.append(&record).await?;
        Ok(record)
    }

    pub async fn list(
        &self,
        school_id: &SchoolId,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AuditRecord>, ItemError> {
        self.store.list(school_id, after, limit).await
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewStatus {
    Blocked,
    Pending { approvals: usize },
    Ready,
}

impl ReviewStatus {
    pub fn required(&self) -> usize {
        2
    }
}

pub struct ReviewService<R, CLK>
where
    R: ReviewStore,
    CLK: Clock,
{
    store: Arc<R>,
    clock: Arc<CLK>,
}

impl<R, CLK> ReviewService<R, CLK>
where
    R: ReviewStore,
    CLK: Clock,
{
    pub fn new(store: Arc<R>, clock: Arc<CLK>) -> Self {
        Self { store, clock }
    }

    pub async fn status(
        &self,
        school_id: &SchoolId,
        operation_id: &str,
    ) -> Result<ReviewStatus, ItemError> {
        let decisions = self.store.list_decisions(school_id, operation_id).await?;
        if decisions.iter().any(|decision| !decision.approved) {
            return Ok(ReviewStatus::Blocked);
        }
        let approvals = decisions.len();
        if approvals >= ReviewStatus::Ready.required() {
            Ok(ReviewStatus::Ready)
        } else {
            Ok(ReviewStatus::Pending { approvals })
        }
    }

    /// 同一 reviewer 重复决策幂等（存储层按 operation + reviewer upsert）。
    pub async fn decide(
        &self,
        actor: &Actor,
        school_id: &SchoolId,
        operation_id: &str,
        approved: bool,
        reason: &str,
    ) -> Result<ReviewStatus, ItemError> {
        if !actor.scope.allows_school(school_id) || operation_id.is_empty() {
            return Err(ItemError::ScopeDenied);
        }
        self.store
            .record_decision(&ReviewDecision {
                operation_id: operation_id.to_owned(),
                school_id: school_id.clone(),
                reviewer: actor.id.clone(),
                approved,
                reason: reason.to_owned(),
                created_at: self.clock.now(),
            })
            .await?;
        self.status(school_id, operation_id).await
    }

    pub async fn require_ready(
        &self,
        school_id: &SchoolId,
        operation_id: &str,
    ) -> Result<(), ItemError> {
        if self.status(school_id, operation_id).await? == ReviewStatus::Ready {
            Ok(())
        } else {
            Err(ItemError::ScopeDenied)
        }
    }
}
