//! 组卷编排：从 ref 拉候选、校验蓝图、调用可取消的求解器；
//! 发布时把 plan 与题目内容固化为不可变快照并导出 ODF。
//! 算法在 domain 中，服务端与桌面端复用同一套口径。

use std::sync::Arc;

use drafftink_contracts::Actor;
use item_domain::{diagnose_shortage, generate_plan, validate_blueprint};
use item_export::{export_odt, ExportInput, ExportedDoc};
use item_ports::{
    Blueprint, CandidateSource, Clock, ExportQuestion, IdGenerator, ItemError, ObjectHash,
    PaperPlan, PaperRecord, PaperStore, StableId,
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

        let paper_id = self.ids.new_id();
        let doc = export_odt(&ExportInput {
            paper_id: &paper_id,
            title: "校本题库试卷",
            school_id: &blueprint.school_id,
            commit: commit_hash,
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
    pub fn export(&self, paper: &PaperRecord) -> Result<ExportedDoc, ItemError> {
        export_odt(&ExportInput {
            paper_id: &paper.paper_id,
            title: "校本题库试卷",
            school_id: &paper.school_id,
            commit: &paper.commit_hash,
            plan: &paper.plan,
            questions: &paper.questions,
            template: None,
        })
    }
}
