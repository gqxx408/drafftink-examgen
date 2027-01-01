//! 组卷编排：从 ref 拉候选、校验蓝图、调用可取消的求解器；
//! 发布时把 plan 与题目内容固化为不可变快照并导出 ODF。
//! 算法在 domain 中，服务端与桌面端复用同一套口径。

use std::sync::Arc;

use drafftink_contracts::{Actor, PaperSnapshot, SnapshotItem, SnapshotOption};
use item_domain::{diagnose_shortage, generate_plan, validate_blueprint};
use item_export::{export_odt, ExportInput, ExportedDoc, PaperEdition};
use item_ports::{
    Blueprint, CandidateSource, Clock, ExportQuestion, IdGenerator, ItemError, ObjectHash,
    PaperPlan, PaperRecord, PaperStore, PlannedItem, StableId,
};
use tracing::warn;

pub struct PaperService<C, P, I, CLK>
where
    C: CandidateSource,
    P: PaperStore,
    I: IdGenerator,
    CLK: Clock,
{
    candidates: Arc<C>,
    papers: Arc<P>,
    ids: Arc<I>,
    clock: Arc<CLK>,
}

impl<C, P, I, CLK> PaperService<C, P, I, CLK>
where
    C: CandidateSource,
    P: PaperStore,
    I: IdGenerator,
    CLK: Clock,
{
    pub fn new(candidates: Arc<C>, papers: Arc<P>, ids: Arc<I>, clock: Arc<CLK>) -> Self {
        Self {
            candidates,
            papers,
            ids,
            clock,
        }
    }

    pub async fn generate(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
        locked: &[StableId],
        cancel: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<PaperPlan, ItemError> {
        if !actor.scope.allows_school(&blueprint.school_id) {
            return Err(ItemError::ScopeDenied);
        }
        validate_blueprint(blueprint)?;
        if cancel() {
            return Err(ItemError::Cancelled);
        }
        let candidates = self
            .candidates
            .collect_candidates(
                &blueprint.school_id,
                &blueprint.repo_id,
                &blueprint.ref_name,
            )
            .await?;
        match generate_plan(blueprint, &candidates, locked, cancel) {
            Ok(plan) => Ok(plan),
            Err(ItemError::BlueprintInfeasible) => {
                let reasons = diagnose_shortage(blueprint, &candidates);
                warn!(?reasons, "组卷蓝图无解");
                Err(ItemError::BlueprintInfeasible)
            }
            Err(err) => Err(err),
        }
    }

    /// 手动微调：换题 / 锁定 / 调序 / 改分值，重算覆盖率与蓝图偏差。
    pub async fn refine(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
        plan: &PaperPlan,
        op: &item_ports::RefineOp,
    ) -> Result<PaperPlan, ItemError> {
        if !actor.scope.allows_school(&blueprint.school_id) {
            return Err(ItemError::ScopeDenied);
        }
        let candidates = self
            .candidates
            .collect_candidates(
                &blueprint.school_id,
                &blueprint.repo_id,
                &blueprint.ref_name,
            )
            .await?;
        item_domain::refine_plan(plan, blueprint, &candidates, op)
    }

    /// 按 plan 顺序从候选池解析题目内容（题干/选项/答案/解析）；预览与发布共用同一口径。
    async fn materialize_questions(
        &self,
        blueprint: &Blueprint,
        plan: &PaperPlan,
    ) -> Result<Vec<ExportQuestion>, ItemError> {
        let candidates = self
            .candidates
            .collect_candidates(
                &blueprint.school_id,
                &blueprint.repo_id,
                &blueprint.ref_name,
            )
            .await?;
        let mut questions = Vec::with_capacity(plan.items.len());
        for item in &plan.items {
            let candidate = candidates
                .iter()
                .find(|candidate| candidate.stable_id == item.stable_id)
                .ok_or(ItemError::NotFound)?;
            questions.push(ExportQuestion {
                stable_id: item.stable_id.clone(),
                stem: candidate.content.stem.clone(),
                answer: candidate.content.answer.clone(),
                analysis: candidate.content.analysis.clone(),
                options: candidate
                    .content
                    .options
                    .iter()
                    .map(|option| (option.id.clone(), option.text.clone()))
                    .collect(),
                score: item.score,
                minutes: item.minutes,
            });
        }
        Ok(questions)
    }

    /// 诊断蓝图缺口：按候选池给出具体原因（如知识点候选不足），不写库。
    /// 与 generate 的无解诊断共用 domain 口径，供前端在求解前提示。
    pub async fn diagnose(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
    ) -> Result<Vec<String>, ItemError> {
        if !actor.scope.allows_school(&blueprint.school_id) {
            return Err(ItemError::ScopeDenied);
        }
        validate_blueprint(blueprint)?;
        let candidates = self
            .candidates
            .collect_candidates(
                &blueprint.school_id,
                &blueprint.repo_id,
                &blueprint.ref_name,
            )
            .await?;
        Ok(diagnose_shortage(blueprint, &candidates))
    }

    /// 发布前预览：解析出完整卷面题目，不写库、不生成 doc_hash。
    pub async fn preview(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
        plan: &PaperPlan,
    ) -> Result<Vec<ExportQuestion>, ItemError> {
        if !actor.scope.allows_school(&blueprint.school_id) {
            return Err(ItemError::ScopeDenied);
        }
        validate_blueprint(blueprint)?;
        self.materialize_questions(blueprint, plan).await
    }

    /// 发布：按 plan 顺序固化题目内容，生成 ODF 的 doc_hash 与 sid，写不可变记录。
    pub async fn publish(
        &self,
        actor: &Actor,
        blueprint: &Blueprint,
        plan: &PaperPlan,
        commit_hash: &ObjectHash,
    ) -> Result<PaperRecord, ItemError> {
        if !actor.scope.allows_school(&blueprint.school_id) {
            return Err(ItemError::ScopeDenied);
        }
        let questions = self.materialize_questions(blueprint, plan).await?;

        let paper_id = self.ids.new_id();
        let doc = export_odt(&ExportInput {
            paper_id: &paper_id,
            title: "校本题库试卷",
            school_id: &blueprint.school_id,
            commit: commit_hash,
            edition: PaperEdition::Student,
            plan,
            questions: &questions,
            template: None,
        })?;
        let paper = PaperRecord {
            paper_id,
            school_id: blueprint.school_id.clone(),
            repo_id: blueprint.repo_id.clone(),
            commit_hash: commit_hash.clone(),
            ref_name: blueprint.ref_name.clone(),
            sid: doc.doc_hash[..16].to_owned(),
            seed: plan.seed,
            doc_hash: doc.doc_hash,
            object_key: doc.object_key,
            blueprint: blueprint.clone(),
            plan: plan.clone(),
            questions,
            created_by: actor.id.clone(),
            created_at: self.clock.now(),
        };
        self.papers.create_paper(&paper).await?;
        Ok(paper)
    }

    /// 按已发布记录重放导出：内容与 doc_hash 一一对应，不依赖 ref 当前指向。
    /// 默认学生版；`export_with_edition` 可指定教师版。
    pub fn export(&self, paper: &PaperRecord) -> Result<ExportedDoc, ItemError> {
        self.export_with_edition(paper, PaperEdition::Student)
    }

    /// 按版本导出学生版 / 教师版 ODT。两版由同一不可变快照重放，
    /// 学生版绝不写入答案与解析。
    pub fn export_with_edition(
        &self,
        paper: &PaperRecord,
        edition: PaperEdition,
    ) -> Result<ExportedDoc, ItemError> {
        export_odt(&ExportInput {
            paper_id: &paper.paper_id,
            title: "校本题库试卷",
            school_id: &paper.school_id,
            commit: &paper.commit_hash,
            edition,
            plan: &paper.plan,
            questions: &paper.questions,
            template: None,
        })
    }

    /// 导出**试卷快照**（契约 [`PaperSnapshot`]）：供错题本离线导入、每题溯源的
    /// 自包含文件。内容取自 questions，知识路径/难度/题型取自 plan（questions
    /// 不带这三项）；纯序列化，零 I/O。
    pub fn export_snapshot(&self, paper: &PaperRecord) -> Result<PaperSnapshot, ItemError> {
        snapshot_from_record(paper)
    }
}

fn snapshot_from_record(paper: &PaperRecord) -> Result<PaperSnapshot, ItemError> {
    use std::collections::BTreeMap;
    let planned: BTreeMap<&str, &PlannedItem> = paper
        .plan
        .items
        .iter()
        .map(|it| (it.stable_id.as_str(), it))
        .collect();
    let items = paper
        .questions
        .iter()
        .map(|q| {
            let p = planned.get(q.stable_id.as_str());
            SnapshotItem {
                item_id: q.stable_id.clone(),
                stem: q.stem.clone(),
                answer: Some(q.answer.clone()),
                options: q
                    .options
                    .iter()
                    .map(|(id, text)| SnapshotOption {
                        id: id.clone(),
                        text: text.clone(),
                    })
                    .collect(),
                score: p.map_or(q.score, |pi| pi.score),
                minutes: Some(q.minutes),
                difficulty: p.map(|pi| enum_to_str(pi.difficulty)),
                item_type: p.map(|pi| enum_to_str(pi.item_type)),
                knowledge_path: p.map(|pi| pi.knowledge_path.clone()),
            }
        })
        .collect();
    let snapshot = PaperSnapshot {
        schema_version: drafftink_contracts::PAPER_SNAPSHOT_VERSION,
        paper_id: paper.paper_id.clone(),
        commit: paper.commit_hash.clone(),
        sid: Some(paper.sid.clone()),
        doc_hash: Some(paper.doc_hash.clone()),
        title: None,
        items,
    };
    snapshot.validate()?;
    Ok(snapshot)
}

/// 枚举 → wire 串（蛇形），与契约 crate 的字符串字段口径一致。
fn enum_to_str<T: serde::Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|x| x.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use item_ports::{CoverageReport, Difficulty, ItemType};

    fn record() -> PaperRecord {
        PaperRecord {
            paper_id: "paper-1".into(),
            school_id: "school-1".into(),
            repo_id: "repo-1".into(),
            commit_hash: "commit-1".into(),
            ref_name: "main".into(),
            sid: "a".repeat(16),
            seed: 7,
            doc_hash: "a".repeat(64),
            object_key: "papers/school-1/aa/abcdef.odt".into(),
            blueprint: Blueprint::default(),
            plan: PaperPlan {
                items: vec![PlannedItem {
                    stable_id: "item-9".into(),
                    blob_hash: "b".repeat(64),
                    score: 3,
                    minutes: 2,
                    knowledge_path: "代数/方程".into(),
                    difficulty: Difficulty::Medium,
                    item_type: ItemType::Choice,
                    locked: false,
                }],
                coverage: CoverageReport::default(),
                seed: 7,
                fitness: 0.0,
            },
            questions: vec![ExportQuestion {
                stable_id: "item-9".into(),
                stem: "$x^2$ 等于".into(),
                answer: "B".into(),
                analysis: "x^2=4 取正值".into(),
                options: vec![("A".into(), "1".into()), ("B".into(), "2".into())],
                score: 3,
                minutes: 2,
            }],
            created_by: "teacher-1".into(),
            created_at: Utc::now(),
        }
    }

    #[test]
    fn snapshot_merges_plan_meta_into_questions() {
        let snap = snapshot_from_record(&record()).unwrap();
        assert_eq!(snap.items.len(), 1);
        let it = &snap.items[0];
        assert_eq!(it.item_id, "item-9");
        assert_eq!(it.knowledge_path.as_deref(), Some("代数/方程"));
        assert_eq!(it.difficulty.as_deref(), Some("medium"));
        assert_eq!(it.item_type.as_deref(), Some("choice"));
        assert_eq!(it.options.len(), 2);
        assert_eq!(it.score, 3);
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("\"schemaVersion\":1"));
        assert!(json.contains("\"knowledgePath\""));
        assert!(snap.validate().is_ok());
    }

    #[test]
    fn snapshot_survives_question_missing_from_plan() {
        let mut r = record();
        r.plan.items.clear();
        let snap = snapshot_from_record(&r).unwrap();
        let it = &snap.items[0];
        assert!(it.difficulty.is_none());
        assert!(it.item_type.is_none());
        assert!(it.knowledge_path.is_none());
        // 分值回退到题目自身分值。
        assert_eq!(it.score, 3);
    }

    #[test]
    fn snapshot_requires_questions() {
        let mut r = record();
        r.questions.clear();
        let err = snapshot_from_record(&r).unwrap_err();
        assert_eq!(err.code(), "E_ITEM_INVALID_ARGUMENT");
    }
}
