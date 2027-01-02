//! PostgreSQL 集成测试。设置 SHARING_TEST_DATABASE_URL 后运行；未设置则打印跳过。
//! 覆盖：适配器往返、outbox 幂等/因果暂存、审计 append-only 触发器、RLS 跨校隔离。

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use drafftink_contracts::{
    Actor, ActorRole, EventEnvelope, EventPayload, FormulaAsset, Scope, SCHEMA_VERSION,
};
use item_ports::{
    AuditRecord, AuditStore, CapabilityAudit, CapabilityAuditStore, CommitRecord,
    FormulaAssetRecord, FormulaAssetStore, GitStore, KnowledgeNode, KnowledgeTreeStore,
    L3SecretRecord, L3SecretStore, OutboxEvent, OutboxStore, PaperPlan, PaperRecord, PaperStore,
    Repo, RepoStore, ReviewDecision, ReviewStore, SchoolId, TreeRecord,
};
use item_storage_pg::PgStore;
use sqlx::{PgPool, Row};

fn db_url() -> Option<String> {
    match std::env::var("SHARING_TEST_DATABASE_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            eprintln!("SKIP PG 集成测试：未设置 SHARING_TEST_DATABASE_URL");
            None
        }
    }
}

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 9, 12, 0, 0).unwrap()
}

fn unique(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4())
}

fn envelope(event_id: &str, school: &str, payload: EventPayload) -> EventEnvelope {
    EventEnvelope {
        event_id: event_id.to_owned(),
        schema_version: SCHEMA_VERSION,
        occurred_at: now(),
        actor: Actor::new("teacher-pg", ActorRole::Teacher, Scope::new(school)),
        payload,
        causes: vec![],
    }
}

fn paper_payload(school: &str) -> EventPayload {
    EventPayload::PaperPublished {
        school_id: school.to_owned(),
        paper_id: "paper-pg".to_owned(),
        commit: "commit-pg".to_owned(),
        doc_hash: Some("hash-pg".to_owned()),
    }
}

#[tokio::test]
async fn pg_adapters_round_trip() {
    let Some(url) = db_url() else { return };
    let pool = PgPool::connect(&url).await.expect("连接测试库失败");
    let store = Arc::new(PgStore::connect_lazy(&url).unwrap());
    let school: SchoolId = unique("school-pg");
    let repo_id = unique("repo-pg");

    // Repo
    store
        .create_repo(&Repo {
            repo_id: repo_id.clone(),
            school_id: school.clone(),
            name: "七年级数学".to_owned(),
            default_branch: "main".to_owned(),
        })
        .await
        .unwrap();
    assert!(store
        .list_repos(&school)
        .await
        .unwrap()
        .iter()
        .any(|repo| repo.repo_id == repo_id));

    // 知识点树
    store
        .put_node(&KnowledgeNode {
            school_id: school.clone(),
            node_id: unique("node-pg"),
            parent_id: None,
            label: "数学".to_owned(),
            path: "数学".to_owned(),
            textbook_tag: None,
            sort_order: 0,
        })
        .await
        .unwrap();
    assert!(!store.list_nodes(&school).await.unwrap().is_empty());

    // L3 密文（明文不落库，这里用任意字节验证二进制往返）
    let stable_id = unique("item-pg");
    store
        .put_secret(&L3SecretRecord {
            school_id: school.clone(),
            stable_id: stable_id.clone(),
            key_id: "l3-pg".to_owned(),
            ciphertext: vec![1, 2, 3, 4],
            created_at: now(),
        })
        .await
        .unwrap();
    let secret = store
        .get_secret(&school, &stable_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(secret.ciphertext, vec![1, 2, 3, 4]);

    // 已校对公式资产
    let asset_id = unique("asset-pg");
    store
        .put_reviewed(&FormulaAssetRecord {
            school_id: school.clone(),
            asset: FormulaAsset {
                asset_id: asset_id.clone(),
                content_hash: "hash-asset".to_owned(),
                latex: r"\frac{a}{b}".to_owned(),
                svg: "minio://svg/1".to_owned(),
                source_mistake_id: "mistake-1".to_owned(),
                reviewed_by: "teacher-pg".to_owned(),
            },
            reviewed_at: now(),
        })
        .await
        .unwrap();
    assert_eq!(
        store
            .get_reviewed(&school, &asset_id)
            .await
            .unwrap()
            .unwrap()
            .asset
            .latex,
        r"\frac{a}{b}"
    );

    // paper 表对 repo(id) 与 git_commit(hash) 有外键，先建 tree + commit。
    let tree_hash = unique("tree-pg");
    let commit_hash = unique("commit-pg");
    store
        .put_tree(&TreeRecord {
            hash: tree_hash.clone(),
            school_id: school.clone(),
            entries: Default::default(),
            created_at: now(),
        })
        .await
        .unwrap();
    store
        .put_commit(&CommitRecord {
            hash: commit_hash.clone(),
            school_id: school.clone(),
            repo_id: repo_id.clone(),
            tree_hash,
            parent_hashes: Vec::new(),
            author: "teacher-pg".to_owned(),
            message: "init".to_owned(),
            created_at: now(),
        })
        .await
        .unwrap();

    // 试卷快照按 (paperId, commit, sid) 三元组拉取
    let paper_id = unique("paper-pg");
    let paper = PaperRecord {
        paper_id: paper_id.clone(),
        school_id: school.clone(),
        repo_id: repo_id.clone(),
        commit_hash: commit_hash.clone(),
        ref_name: "main".to_owned(),
        sid: "sid-pg".to_owned(),
        seed: 7,
        doc_hash: "hash-pg".to_owned(),
        object_key: "minio://paper/1.odt".to_owned(),
        blueprint: Default::default(),
        plan: PaperPlan {
            items: Vec::new(),
            coverage: Default::default(),
            seed: 7,
            fitness: 0.0,
        },
        questions: Vec::new(),
        created_by: "teacher-pg".to_owned(),
        created_at: now(),
    };
    store.create_paper(&paper).await.unwrap();
    assert!(store.get_paper(&school, &paper_id).await.unwrap().is_some());
    assert!(store
        .get_by_ref(&school, &paper_id, &commit_hash, "sid-pg")
        .await
        .unwrap()
        .is_some());
    assert!(store
        .get_by_ref(&school, &paper_id, "wrong-commit", "sid-pg")
        .await
        .unwrap()
        .is_none());

    // 审计只记录哈希
    let audit_id = unique("audit-pg");
    AuditStore::append(
        store.as_ref(),
        &AuditRecord {
            audit_id: audit_id.clone(),
            school_id: school.clone(),
            actor: "teacher-pg".to_owned(),
            action: "paper.publish".to_owned(),
            subject: paper_id.clone(),
            payload_hash: "hash".to_owned(),
            created_at: now(),
        },
    )
    .await
    .unwrap();
    assert!(AuditStore::list(store.as_ref(), &school, None, 10)
        .await
        .unwrap()
        .iter()
        .any(|record| record.audit_id == audit_id));

    // 双人复核
    let operation_id = unique("op-pg");
    for reviewer in ["dean-pg", "admin-pg"] {
        store
            .record_decision(&ReviewDecision {
                operation_id: operation_id.clone(),
                school_id: school.clone(),
                reviewer: reviewer.to_owned(),
                approved: true,
                reason: "ok".to_owned(),
                created_at: now(),
            })
            .await
            .unwrap();
    }
    assert_eq!(
        store
            .list_decisions(&school, &operation_id)
            .await
            .unwrap()
            .len(),
        2
    );

    // 卡券签发审计
    let jti = unique("jti-pg");
    store
        .record_issue(&CapabilityAudit {
            jti: jti.clone(),
            school_id: school.clone(),
            paper_id: paper_id.clone(),
            actor: "teacher-pg".to_owned(),
            audience: "mistakes".to_owned(),
            expires_at: now(),
            created_at: now(),
            revoked_at: None,
        })
        .await
        .unwrap();
    assert!(store.get_audit(&school, &jti).await.unwrap().is_some());

    pool.close().await;
}

#[tokio::test]
async fn outbox_is_idempotent_and_stages_causal_dependencies() {
    let Some(url) = db_url() else { return };
    let store = Arc::new(PgStore::connect_lazy(&url).unwrap());
    let school: SchoolId = unique("school-outbox");
    let first_id = unique("evt-first");
    let second_id = unique("evt-second");

    let first = OutboxEvent {
        seq: 0,
        envelope: envelope(&first_id, &school, paper_payload(&school)),
        depends_on: Vec::new(),
        acked_at: None,
        created_at: now(),
    };
    let second = OutboxEvent {
        seq: 0,
        envelope: envelope(
            &second_id,
            &school,
            EventPayload::GradeUpdated {
                school_id: school.clone(),
                class_id: "class-pg".to_owned(),
                subject_id: "math".to_owned(),
                record_id: "record-pg".to_owned(),
            },
        ),
        depends_on: vec![first_id.clone()],
        acked_at: None,
        created_at: now(),
    };

    // AuditStore::append 也在 scope，用完全限定消歧。
    OutboxStore::append(store.as_ref(), &school, &first)
        .await
        .unwrap();
    OutboxStore::append(store.as_ref(), &school, &first)
        .await
        .unwrap(); // 幂等
    OutboxStore::append(store.as_ref(), &school, &second)
        .await
        .unwrap();

    let pending = store.list_pending(&school, 0, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].envelope.event_id, first_id);

    assert!(store.ack(&school, &first_id).await.unwrap());
    assert!(!store.ack(&school, &first_id).await.unwrap()); // 重复确认幂等
    let pending = store.list_pending(&school, 0, 10).await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].envelope.event_id, second_id);
    assert_eq!(pending[0].depends_on, vec![first_id.clone()]);

    assert!(store.ack(&school, &second_id).await.unwrap());
    assert!(store.list_pending(&school, 0, 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn audit_log_rejects_update_and_delete() {
    let Some(url) = db_url() else { return };
    let pool = PgPool::connect(&url).await.unwrap();
    let audit_id = unique("audit-trigger");

    sqlx::query(
        "INSERT INTO audit_log(audit_id, school_id, actor, action, subject, payload_hash) \
         VALUES ($1,'school-trigger','actor','action','subject','hash')",
    )
    .bind(&audit_id)
    .execute(&pool)
    .await
    .unwrap();

    assert!(
        sqlx::query("UPDATE audit_log SET action = 'tampered' WHERE audit_id = $1")
            .bind(&audit_id)
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(sqlx::query("DELETE FROM audit_log WHERE audit_id = $1")
        .bind(&audit_id)
        .execute(&pool)
        .await
        .is_err());

    let count: i64 = sqlx::query("SELECT count(*) FROM audit_log WHERE audit_id = $1")
        .bind(&audit_id)
        .fetch_one(&pool)
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
    pool.close().await;
}

#[tokio::test]
async fn rls_isolates_schools_for_application_role() {
    let Some(url) = db_url() else { return };
    let admin = PgPool::connect(&url).await.unwrap();
    let role_name = "sharing_rls_test";

    sqlx::query(&format!(
        "DO $$ BEGIN IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = '{role_name}') \
         THEN CREATE ROLE {role_name} LOGIN PASSWORD 'rls-test-pass'; END IF; END $$;"
    ))
    .execute(&admin)
    .await
    .unwrap();
    sqlx::query(&format!("GRANT USAGE ON SCHEMA public TO {role_name}"))
        .execute(&admin)
        .await
        .unwrap();
    sqlx::query(&format!(
        "GRANT SELECT ON ALL TABLES IN SCHEMA public TO {role_name}"
    ))
    .execute(&admin)
    .await
    .unwrap();

    let school_a = unique("school-rls-a");
    let school_b = unique("school-rls-b");
    let repo_a = unique("repo-rls-a");
    let repo_b = unique("repo-rls-b");
    for (repo_id, school) in [(&repo_a, &school_a), (&repo_b, &school_b)] {
        sqlx::query(
            "INSERT INTO repo(id, school_id, name, default_branch) VALUES ($1,$2,'math','main')",
        )
        .bind(repo_id)
        .bind(school)
        .execute(&admin)
        .await
        .unwrap();
    }

    // 用环境变量里的 host/db 部分，换成低权限角色连接。
    let tail = url.split('@').nth(1).expect("database URL 应包含 @");
    let role_url = format!("postgres://{role_name}:rls-test-pass@{tail}");
    let app = PgPool::connect(&role_url).await.unwrap();
    // SET 不支持参数绑定；且 pool 可能换连接，必须在同一事务内 set_config(..., true)。
    let mut tx = app.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.school_id', $1, true)")
        .bind(&school_a)
        .execute(&mut *tx)
        .await
        .unwrap();
    let visible: Vec<String> = sqlx::query("SELECT id FROM repo")
        .fetch_all(&mut *tx)
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(visible, vec![repo_a]);
    assert!(!visible.contains(&repo_b));
    tx.commit().await.unwrap();

    // 新事务不设置 app.school_id 时默认拒绝（current_setting(..., true) 为 NULL）。
    let mut tx = app.begin().await.unwrap();
    let empty: Vec<String> = sqlx::query("SELECT id FROM repo")
        .fetch_all(&mut *tx)
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert!(empty.is_empty());
    tx.commit().await.unwrap();

    app.close().await;
    admin.close().await;
}

#[tokio::test]
async fn item_stats_upsert_is_idempotent_by_event_id_and_scoped() {
    use item_ports::{ItemStatEntry, ItemStatsStore};

    let Some(url) = db_url() else { return };
    let store = PgStore::connect_lazy(&url).unwrap();
    let school = unique("school-stat");
    let other_school = unique("school-stat-other");

    let entries = vec![ItemStatEntry {
        stable_id: "item-stat-1".into(),
        correct_rate: 0.8,
        discrimination: 0.5,
        used_count: 4,
        minutes: 6,
    }];
    assert!(store
        .upsert_item_stats(&school, "evt-stat-1", &entries)
        .await
        .unwrap());
    // 同 event_id 重放：不得重复累加 used_count 或覆盖统计。
    assert!(!store
        .upsert_item_stats(&school, "evt-stat-1", &entries)
        .await
        .unwrap());
    // 另一所学校同名 event_id 独立生效。
    assert!(store
        .upsert_item_stats(&other_school, "evt-stat-1", &entries)
        .await
        .unwrap());

    let stats = store.list_item_stats(&school).await.unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].used_count, 4);
    assert_eq!(stats[0].correct_rate, 0.8);
    assert!(
        (stats[0].quality_score - item_ports::compute_quality_score(0.8, 0.5, 4)).abs() < 1e-12
    );
    assert_eq!(store.list_item_stats(&other_school).await.unwrap().len(), 1);

    // 非法比例拒绝写入。
    let bad = vec![ItemStatEntry {
        correct_rate: 1.5,
        ..entries[0].clone()
    }];
    assert_eq!(
        store.upsert_item_stats(&school, "evt-stat-bad", &bad).await,
        Err(item_ports::ItemError::InvalidArgument)
    );
}

#[tokio::test]
async fn paper_task_shared_store_cancel_semantics() {
    use item_ports::{PaperTask, PaperTaskStatus, PaperTaskStore};

    let Some(url) = db_url() else { return };
    let pool = PgPool::connect(&url).await.unwrap();
    let store = PgStore::new(pool);
    let school = unique("school-task");
    let other = unique("school-other");
    let task_id = unique("task");

    let task = PaperTask {
        task_id: task_id.clone(),
        school_id: school.clone(),
        status: PaperTaskStatus::Running,
        progress: 10,
        plan: None,
        error_code: None,
        created_at: now(),
        finished_at: None,
    };
    store.create_task(&task).await.unwrap();
    assert_eq!(
        store.get_task(&school, &task_id).await.unwrap().unwrap().status,
        PaperTaskStatus::Running
    );
    assert_eq!(store.get_task(&other, &task_id).await.unwrap(), None);

    // 首次取消置位共享标志并清空进度；重复取消幂等。
    assert!(store.request_cancel(&school, &task_id, now()).await.unwrap());
    assert!(!store.request_cancel(&school, &task_id, now()).await.unwrap());
    assert!(store.is_cancel_requested(&school, &task_id).await.unwrap());

    let cancelled = store.get_task(&school, &task_id).await.unwrap().unwrap();
    assert_eq!(cancelled.status, PaperTaskStatus::Cancelled);
    assert_eq!(cancelled.progress, 0);
    assert!(cancelled.plan.is_none());

    // 终态不可被 worker 回写覆盖。
    let mut stale = cancelled.clone();
    stale.status = PaperTaskStatus::Completed;
    stale.progress = 100;
    store.update_task(&school, &stale).await.unwrap();
    assert_eq!(
        store.get_task(&school, &task_id).await.unwrap().unwrap().status,
        PaperTaskStatus::Cancelled
    );
}
