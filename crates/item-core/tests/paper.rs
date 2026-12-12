//! M2：发布不可变试卷快照与按引用重放导出的编排测试（内存适配器，零外部服务）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use drafftink_contracts::{Actor, ActorRole, Scope};
use item_core::PaperService;
use item_export::read_content_xml;
use item_ports::{
    Blueprint, CandidateItem, CandidateSource, Clock, CoverageReport, Difficulty, DifficultyMix,
    IdGenerator, ItemContent, ItemError, ItemType, KnowledgeQuota, PaperPlan, PaperRecord,
    PaperStore, PlannedItem,
};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, 12, 0, 0).unwrap()
}

struct StaticCandidates {
    items: Vec<CandidateItem>,
}

#[async_trait]
impl CandidateSource for StaticCandidates {
    async fn collect_candidates(
        &self,
        _school_id: &item_ports::SchoolId,
        _repo_id: &item_ports::RepoId,
        _ref_name: &str,
    ) -> Result<Vec<CandidateItem>, ItemError> {
        Ok(self.items.clone())
    }
}

#[derive(Default)]
struct MemoryPapers(Mutex<HashMap<String, PaperRecord>>);

#[async_trait]
impl PaperStore for MemoryPapers {
    async fn create_paper(&self, paper: &PaperRecord) -> Result<(), ItemError> {
        self.0
            .lock()
            .unwrap()
            .insert(paper.paper_id.clone(), paper.clone());
        Ok(())
    }

    async fn get_paper(
        &self,
        school_id: &item_ports::SchoolId,
        paper_id: &str,
    ) -> Result<Option<PaperRecord>, ItemError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(paper_id)
            .filter(|paper| paper.school_id == *school_id)
            .cloned())
    }

    async fn get_by_ref(
        &self,
        school_id: &item_ports::SchoolId,
        paper_id: &str,
        commit: &str,
        sid: &str,
    ) -> Result<Option<PaperRecord>, ItemError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(paper_id)
            .filter(|paper| {
                paper.school_id == *school_id && paper.commit_hash == commit && paper.sid == sid
            })
            .cloned())
    }
}

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        now()
    }
}

struct CountingIds;
impl IdGenerator for CountingIds {
    fn new_id(&self) -> String {
        "paper-1".to_owned()
    }
}

type Service = PaperService<StaticCandidates, MemoryPapers, CountingIds, FixedClock>;

fn actor(school_id: &str) -> Actor {
    Actor::new("teacher-1", ActorRole::Teacher, Scope::new(school_id))
}

fn blueprint() -> Blueprint {
    Blueprint {
        school_id: "school-1".to_owned(),
        repo_id: "math-g7".to_owned(),
        ref_name: "v2026-autumn".to_owned(),
        knowledge_quotas: vec![KnowledgeQuota {
            path: "一元二次方程".to_owned(),
            count: 1,
        }],
        difficulty_mix: DifficultyMix {
            easy: 0,
            medium: 1,
            hard: 0,
        },
        type_quotas: vec![item_ports::TypeQuota {
            item_type: ItemType::Choice,
            count: 1,
        }],
        total_score: 10,
        max_minutes: 15,
        exclusions: Vec::new(),
        seed: 7,
    }
}

fn plan() -> PaperPlan {
    PaperPlan {
        items: vec![PlannedItem {
            stable_id: "i1".to_owned(),
            blob_hash: "blob-1".to_owned(),
            score: 10,
            minutes: 15,
            knowledge_path: "一元二次方程".to_owned(),
            difficulty: Difficulty::Medium,
            item_type: ItemType::Choice,
            locked: false,
        }],
        coverage: CoverageReport {
            knowledge_hits: [("一元二次方程".to_owned(), 1usize)].into_iter().collect(),
            difficulty_hits: [("medium".to_owned(), 1usize)].into_iter().collect(),
            type_hits: [("choice".to_owned(), 1usize)].into_iter().collect(),
            total_score: 10,
            estimated_minutes: 15,
        },
        seed: 7,
        fitness: 0.0,
    }
}

fn service() -> (Arc<MemoryPapers>, Service) {
    let mut content = ItemContent {
        stem: r"求 $x^2$ 的值".to_owned(),
        answer: "A".to_owned(),
        difficulty: Difficulty::Medium,
        item_type: ItemType::Choice,
        score: 10,
        ..ItemContent::default()
    };
    content.knowledge_points = vec!["一元二次方程".to_owned()];
    let candidates = StaticCandidates {
        items: vec![CandidateItem {
            stable_id: "i1".to_owned(),
            blob_hash: "blob-1".to_owned(),
            content,
            quality_score: 0.9,
            used_count: 0,
            minutes: 15,
        }],
    };
    let papers = Arc::new(MemoryPapers::default());
    let handle = papers.clone();
    let service = PaperService::new(
        Arc::new(candidates),
        papers,
        Arc::new(CountingIds),
        Arc::new(FixedClock),
    );
    (handle, service)
}

#[tokio::test]
async fn publish_freezes_snapshot_and_doc_hash() {
    let (papers, service) = service();
    let bp = blueprint();
    let published = service
        .publish(&actor("school-1"), &bp, &plan(), &"commit-1".to_owned())
        .await
        .unwrap();

    assert_eq!(published.paper_id, "paper-1");
    assert_eq!(published.sid.len(), 16);
    assert_eq!(published.doc_hash.len(), 64);
    assert_eq!(published.questions[0].stem, r"求 $x^2$ 的值");
    assert_eq!(published.created_at, now());

    let replayed = papers
        .get_by_ref(
            &"school-1".to_owned(),
            "paper-1",
            "commit-1",
            &published.sid,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(replayed, published);

    let doc = service.export(&replayed).unwrap();
    assert_eq!(doc.doc_hash, published.doc_hash);
    let xml = read_content_xml(&doc.odt).unwrap();
    assert!(xml.contains("<msup>"));
    assert!(xml.contains("答题卡"));
    assert!(xml.contains("组卷报告"));
}

#[tokio::test]
async fn publish_denies_other_school() {
    let (_, service) = service();
    let err = service
        .publish(&actor("school-2"), &blueprint(), &plan(), &"c1".to_owned())
        .await
        .unwrap_err();
    assert_eq!(err, ItemError::ScopeDenied);
}
