//! 组卷手动微调。所有操作都是纯函数：输入计划、蓝图与候选池，输出新计划；
//! 每次操作后都用与自动组卷相同的口径重算覆盖率与适应度。

use std::collections::{BTreeMap, BTreeSet};

use item_ports::{Blueprint, CandidateItem, ItemError, PaperPlan, PlannedItem, RefineOp, StableId};

use crate::solver::{matches_path, recompute_plan};

fn position_of(items: &[PlannedItem], stable_id: &str) -> Result<usize, ItemError> {
    items
        .iter()
        .position(|item| item.stable_id == stable_id)
        .ok_or(ItemError::NotFound)
}

fn candidate_of<'a>(
    candidates: &'a [CandidateItem],
    stable_id: &str,
) -> Result<&'a CandidateItem, ItemError> {
    candidates
        .iter()
        .find(|candidate| candidate.stable_id == stable_id)
        .ok_or(ItemError::NotFound)
}

fn from_candidate(original: &PlannedItem, candidate: &CandidateItem, locked: bool) -> PlannedItem {
    PlannedItem {
        stable_id: candidate.stable_id.clone(),
        blob_hash: candidate.blob_hash.clone(),
        score: original.score,
        minutes: if candidate.minutes > 0 {
            candidate.minutes
        } else {
            1
        },
        knowledge_path: original.knowledge_path.clone(),
        difficulty: original.difficulty,
        item_type: original.item_type,
        locked,
    }
}

/// 替换题必须与原题同知识点桶、同难度、同题型，否则蓝图会静默漂移。
fn same_bucket(original: &PlannedItem, candidate: &CandidateItem) -> bool {
    original.difficulty == candidate.content.difficulty
        && original.item_type == candidate.content.item_type
        && matches_path(
            &candidate.content.knowledge_points,
            &original.knowledge_path,
        )
}

pub fn refine_plan(
    plan: &PaperPlan,
    blueprint: &Blueprint,
    candidates: &[CandidateItem],
    op: &RefineOp,
) -> Result<PaperPlan, ItemError> {
    let mut items = plan.items.clone();
    match op {
        RefineOp::Lock { stable_id, locked } => {
            let position = position_of(&items, stable_id)?;
            items[position].locked = *locked;
        }
        RefineOp::Swap {
            stable_id,
            replacement,
        } => {
            if replacement == stable_id {
                return Err(ItemError::InvalidArgument);
            }
            if items.iter().any(|item| item.stable_id == *replacement) {
                return Err(ItemError::InvalidArgument);
            }
            let position = position_of(&items, stable_id)?;
            if items[position].locked {
                return Err(ItemError::InvalidArgument);
            }
            let candidate = candidate_of(candidates, replacement)?;
            if !same_bucket(&items[position], candidate) {
                return Err(ItemError::InvalidArgument);
            }
            items[position] = from_candidate(&items[position], candidate, false);
        }
        RefineOp::Reroll { stable_id, seed } => {
            let position = position_of(&items, stable_id)?;
            if items[position].locked {
                return Err(ItemError::InvalidArgument);
            }
            let original = items[position].clone();
            let mut pool: Vec<&CandidateItem> = candidates
                .iter()
                .filter(|candidate| {
                    !items
                        .iter()
                        .any(|item| item.stable_id == candidate.stable_id)
                        && same_bucket(&original, candidate)
                })
                .collect();
            pool.sort_by(|left, right| left.stable_id.cmp(&right.stable_id));
            if pool.is_empty() {
                return Err(ItemError::BlueprintInfeasible);
            }
            let chosen = pool[*seed as usize % pool.len()];
            items[position] = from_candidate(&original, chosen, false);
        }
        RefineOp::Reorder { order } => {
            if order.len() != items.len()
                || order.iter().collect::<BTreeSet<&StableId>>().len() != items.len()
            {
                return Err(ItemError::InvalidArgument);
            }
            let mut by_id: BTreeMap<&str, PlannedItem> = items
                .iter()
                .map(|item| (item.stable_id.as_str(), item.clone()))
                .collect();
            let mut reordered = Vec::with_capacity(order.len());
            for stable_id in order {
                reordered.push(
                    by_id
                        .remove(stable_id.as_str())
                        .ok_or(ItemError::InvalidArgument)?,
                );
            }
            items = reordered;
        }
        RefineOp::Rescore { stable_id, score } => {
            if *score <= 0 {
                return Err(ItemError::InvalidArgument);
            }
            let position = position_of(&items, stable_id)?;
            items[position].score = *score;
        }
    }

    let (coverage, fitness) = recompute_plan(blueprint, &items, candidates)?;
    Ok(PaperPlan {
        items,
        coverage,
        seed: plan.seed,
        fitness,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use item_ports::{Difficulty, ItemContent, ItemType};

    fn candidate(id: &str, difficulty: Difficulty, item_type: ItemType) -> CandidateItem {
        let mut content = ItemContent {
            stem: format!("题干 {id}"),
            difficulty,
            item_type,
            score: 10,
            ..ItemContent::default()
        };
        content.knowledge_points = vec!["数学/圆".to_owned()];
        CandidateItem {
            stable_id: id.to_owned(),
            blob_hash: format!("blob-{id}"),
            content,
            quality_score: 0.5,
            used_count: 0,
            minutes: 10,
        }
    }

    fn fixture() -> (Blueprint, Vec<CandidateItem>, PaperPlan) {
        let blueprint = Blueprint {
            school_id: "school-1".to_owned(),
            repo_id: "math-g7".to_owned(),
            ref_name: "main".to_owned(),
            total_score: 20,
            max_minutes: 30,
            seed: 7,
            ..Blueprint::default()
        };
        let candidates = vec![
            candidate("a", Difficulty::Easy, ItemType::Choice),
            candidate("b", Difficulty::Easy, ItemType::Choice),
            candidate("c", Difficulty::Easy, ItemType::Choice),
            candidate("other", Difficulty::Hard, ItemType::Essay),
        ];
        let items = vec![
            PlannedItem {
                stable_id: "a".to_owned(),
                blob_hash: "blob-a".to_owned(),
                score: 10,
                minutes: 10,
                knowledge_path: "数学/圆".to_owned(),
                difficulty: Difficulty::Easy,
                item_type: ItemType::Choice,
                locked: false,
            },
            PlannedItem {
                stable_id: "b".to_owned(),
                blob_hash: "blob-b".to_owned(),
                score: 10,
                minutes: 10,
                knowledge_path: "数学/圆".to_owned(),
                difficulty: Difficulty::Easy,
                item_type: ItemType::Choice,
                locked: false,
            },
        ];
        let plan = PaperPlan {
            items,
            coverage: Default::default(),
            seed: 7,
            fitness: 0.0,
        };
        (blueprint, candidates, plan)
    }

    #[test]
    fn swap_keeps_bucket_and_recomputes_coverage() {
        let (blueprint, candidates, plan) = fixture();
        let refined = refine_plan(
            &plan,
            &blueprint,
            &candidates,
            &RefineOp::Swap {
                stable_id: "a".to_owned(),
                replacement: "c".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(refined.items[0].stable_id, "c");
        assert_eq!(refined.items[0].score, 10);
        assert_eq!(refined.coverage.total_score, 20);
        assert_eq!(refined.seed, plan.seed);
    }

    #[test]
    fn cross_bucket_swap_and_duplicate_are_rejected() {
        let (blueprint, candidates, plan) = fixture();
        assert_eq!(
            refine_plan(
                &plan,
                &blueprint,
                &candidates,
                &RefineOp::Swap {
                    stable_id: "a".to_owned(),
                    replacement: "other".to_owned(),
                },
            ),
            Err(ItemError::InvalidArgument)
        );
        assert_eq!(
            refine_plan(
                &plan,
                &blueprint,
                &candidates,
                &RefineOp::Swap {
                    stable_id: "a".to_owned(),
                    replacement: "b".to_owned(),
                },
            ),
            Err(ItemError::InvalidArgument)
        );
    }

    #[test]
    fn locked_item_cannot_be_swapped_or_rerolled() {
        let (blueprint, candidates, plan) = fixture();
        let locked = refine_plan(
            &plan,
            &blueprint,
            &candidates,
            &RefineOp::Lock {
                stable_id: "a".to_owned(),
                locked: true,
            },
        )
        .unwrap();
        assert!(locked.items[0].locked);
        assert_eq!(
            refine_plan(
                &locked,
                &blueprint,
                &candidates,
                &RefineOp::Reroll {
                    stable_id: "a".to_owned(),
                    seed: 1,
                },
            ),
            Err(ItemError::InvalidArgument)
        );
        assert_eq!(
            refine_plan(
                &locked,
                &blueprint,
                &candidates,
                &RefineOp::Swap {
                    stable_id: "a".to_owned(),
                    replacement: "c".to_owned(),
                },
            ),
            Err(ItemError::InvalidArgument)
        );
    }

    #[test]
    fn reroll_is_deterministic_by_seed() {
        let (blueprint, candidates, plan) = fixture();
        let a = refine_plan(
            &plan,
            &blueprint,
            &candidates,
            &RefineOp::Reroll {
                stable_id: "a".to_owned(),
                seed: 0,
            },
        )
        .unwrap();
        let b = refine_plan(
            &plan,
            &blueprint,
            &candidates,
            &RefineOp::Reroll {
                stable_id: "a".to_owned(),
                seed: 0,
            },
        )
        .unwrap();
        assert_eq!(a.items[0].stable_id, b.items[0].stable_id);
        assert_ne!(a.items[0].stable_id, "a");
    }

    #[test]
    fn reorder_and_rescore_update_plan() {
        let (blueprint, candidates, plan) = fixture();
        let reordered = refine_plan(
            &plan,
            &blueprint,
            &candidates,
            &RefineOp::Reorder {
                order: vec!["b".to_owned(), "a".to_owned()],
            },
        )
        .unwrap();
        assert_eq!(reordered.items[0].stable_id, "b");

        let rescored = refine_plan(
            &reordered,
            &blueprint,
            &candidates,
            &RefineOp::Rescore {
                stable_id: "b".to_owned(),
                score: 15,
            },
        )
        .unwrap();
        assert_eq!(rescored.coverage.total_score, 25);

        assert_eq!(
            refine_plan(
                &plan,
                &blueprint,
                &candidates,
                &RefineOp::Reorder {
                    order: vec!["a".to_owned(), "a".to_owned()],
                },
            ),
            Err(ItemError::InvalidArgument)
        );
    }

    #[test]
    fn unknown_item_is_not_found() {
        let (blueprint, candidates, plan) = fixture();
        assert_eq!(
            refine_plan(
                &plan,
                &blueprint,
                &candidates,
                &RefineOp::Lock {
                    stable_id: "missing".to_owned(),
                    locked: true,
                },
            ),
            Err(ItemError::NotFound)
        );
    }
}
