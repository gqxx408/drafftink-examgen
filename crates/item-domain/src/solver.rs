//! 组卷约束求解。输入双向细目表与候选池，先分桶筛候选，再局部搜索优化；
//! 同一蓝图 + 同一 ref + 同一 seed 产出同一套卷，长任务可取消。

use std::collections::{BTreeMap, BTreeSet};

use item_ports::{
    Blueprint, CandidateItem, CoverageReport, Difficulty, ItemError, ItemType, PaperPlan,
    PlannedItem, StableId,
};

const MAX_ITERATIONS: usize = 240;
const ACCEPT_WORST_PERCENT: u64 = 8;

/// 可复现的 xorshift64*。不依赖平台 RNG，跨端同种子序列一致。
struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn index(&mut self, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        (self.next_u64() % len as u64) as usize
    }
}

fn type_key(item_type: ItemType) -> &'static str {
    match item_type {
        ItemType::Choice => "choice",
        ItemType::Fill => "fill",
        ItemType::Essay => "essay",
        ItemType::Judgment => "judgment",
        ItemType::ShortAnswer => "short_answer",
    }
}

fn type_rank(item_type: ItemType) -> u8 {
    match item_type {
        ItemType::Choice => 0,
        ItemType::Fill => 1,
        ItemType::Judgment => 2,
        ItemType::ShortAnswer => 3,
        ItemType::Essay => 4,
    }
}

fn difficulty_key(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Easy => "easy",
        Difficulty::Medium => "medium",
        Difficulty::Hard => "hard",
    }
}

fn difficulty_rank(difficulty: Difficulty) -> u8 {
    match difficulty {
        Difficulty::Easy => 0,
        Difficulty::Medium => 1,
        Difficulty::Hard => 2,
    }
}

pub(crate) fn matches_path(points: &[String], quota_path: &str) -> bool {
    points
        .iter()
        .any(|path| path == quota_path || path.starts_with(&format!("{quota_path}/")))
}

/// 校验蓝图内部一致性，返回题量。题量不一致说明蓝图本身有错，不是题库无解。
pub fn validate_blueprint(blueprint: &Blueprint) -> Result<usize, ItemError> {
    if blueprint.total_score <= 0 || blueprint.max_minutes <= 0 {
        return Err(ItemError::InvalidArgument);
    }
    let count = blueprint
        .knowledge_quotas
        .iter()
        .map(|q| q.count)
        .sum::<usize>();
    if count == 0
        || blueprint.knowledge_quotas.iter().any(|q| q.count == 0)
        || blueprint.type_quotas.iter().any(|q| q.count == 0)
    {
        return Err(ItemError::InvalidArgument);
    }
    let difficulty_count = blueprint.difficulty_mix.easy
        + blueprint.difficulty_mix.medium
        + blueprint.difficulty_mix.hard;
    let type_count = blueprint.type_quotas.iter().map(|q| q.count).sum::<usize>();
    if difficulty_count != count || type_count != count {
        return Err(ItemError::InvalidArgument);
    }
    Ok(count)
}

/// 无解时给出具体缺口，如“二次函数难题候选不足 2 道”。
pub fn diagnose_shortage(blueprint: &Blueprint, candidates: &[CandidateItem]) -> Vec<String> {
    let excluded: BTreeSet<&str> = blueprint.exclusions.iter().map(String::as_str).collect();
    let mut reasons = Vec::new();
    for quota in &blueprint.knowledge_quotas {
        let available = candidates
            .iter()
            .filter(|c| !excluded.contains(c.stable_id.as_str()))
            .filter(|c| matches_path(&c.content.knowledge_points, &quota.path))
            .count();
        if available < quota.count {
            reasons.push(format!(
                "知识点 {} 候选不足：需要 {} 道，实际 {} 道",
                quota.path, quota.count, available
            ));
        }
    }
    reasons
}

fn candidate_minutes(candidate: &CandidateItem) -> i32 {
    if candidate.minutes > 0 {
        candidate.minutes
    } else {
        1
    }
}

fn evaluate(
    blueprint: &Blueprint,
    candidates: &[CandidateItem],
    chosen: &[Vec<usize>],
    target_count: usize,
) -> f64 {
    let selected: Vec<&CandidateItem> = chosen
        .iter()
        .flat_map(|bucket| bucket.iter().map(|&index| &candidates[index]))
        .collect();
    evaluate_selection(blueprint, &selected, target_count)
}

fn evaluate_selection(
    blueprint: &Blueprint,
    selected: &[&CandidateItem],
    target_count: usize,
) -> f64 {
    let mut difficulty_hits = BTreeMap::from([("easy", 0usize), ("medium", 0), ("hard", 0)]);
    let mut type_hits = BTreeMap::new();
    for candidate in selected {
        *difficulty_hits
            .entry(difficulty_key(candidate.content.difficulty))
            .or_default() += 1;
        *type_hits
            .entry(type_key(candidate.content.item_type))
            .or_default() += 1;
    }

    let denominator = target_count.max(1) as f64;
    let difficulty_penalty = (difficulty_hits["easy"] as isize
        - blueprint.difficulty_mix.easy as isize)
        .unsigned_abs() as f64
        / denominator
        + (difficulty_hits["medium"] as isize - blueprint.difficulty_mix.medium as isize)
            .unsigned_abs() as f64
            / denominator
        + (difficulty_hits["hard"] as isize - blueprint.difficulty_mix.hard as isize).unsigned_abs()
            as f64
            / denominator;

    let mut type_penalty = 0.0;
    for quota in &blueprint.type_quotas {
        let actual = type_hits
            .get(type_key(quota.item_type))
            .copied()
            .unwrap_or(0);
        type_penalty +=
            (actual as isize - quota.count as isize).unsigned_abs() as f64 / denominator;
    }

    let repeat_penalty: f64 = selected
        .iter()
        .map(|c| c.used_count as f64 / 100.0)
        .sum::<f64>()
        / denominator;
    let total_minutes: i32 = selected.iter().map(|c| candidate_minutes(c)).sum();
    let timeout_penalty = if total_minutes > blueprint.max_minutes {
        (total_minutes - blueprint.max_minutes) as f64 / blueprint.max_minutes.max(1) as f64
    } else {
        0.0
    };
    let quality_bonus = if selected.is_empty() {
        0.0
    } else {
        let mut sorted = selected.to_vec();
        sorted.sort_by(|a, b| {
            a.stable_id
                .cmp(&b.stable_id)
                .then_with(|| a.quality_score.total_cmp(&b.quality_score))
        });
        sorted.iter().map(|c| c.quality_score).sum::<f64>() / denominator
    };

    // 适应度 = w1·蓝图偏差 + w2·难度偏差 + w3·重复惩罚 + w4·超时惩罚 − 质量奖励
    type_penalty + difficulty_penalty + 2.0 * repeat_penalty + 3.0 * timeout_penalty
        - 0.25 * quality_bonus
}

fn allocate_scores(total_score: i32, weights: &[i32]) -> Vec<i32> {
    let count = weights.len();
    if count == 0 {
        return Vec::new();
    }
    let base = total_score / count as i32;
    let mut scores = vec![base; count];
    let mut remainder = (total_score - base * count as i32) as usize;
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&index| std::cmp::Reverse((weights[index], std::cmp::Reverse(index))));
    for index in order {
        if remainder == 0 {
            break;
        }
        scores[index] += 1;
        remainder -= 1;
    }
    scores
}

/// 生成试卷方案。cancel 在每轮迭代检查，返回 true 立即以 E_ITEM_CANCELLED 终止。
pub fn generate_plan(
    blueprint: &Blueprint,
    candidates: &[CandidateItem],
    locked: &[StableId],
    cancel: &(dyn Fn() -> bool + Send + Sync),
) -> Result<PaperPlan, ItemError> {
    let target_count = validate_blueprint(blueprint)?;
    if cancel() {
        return Err(ItemError::Cancelled);
    }

    let excluded: BTreeSet<&str> = blueprint.exclusions.iter().map(String::as_str).collect();
    let locked_set: BTreeSet<&str> = locked.iter().map(String::as_str).collect();
    let mut used: BTreeSet<&str> = excluded.clone();
    let mut buckets: Vec<Vec<usize>> = Vec::with_capacity(blueprint.knowledge_quotas.len());
    let mut pools: Vec<Vec<usize>> = Vec::with_capacity(blueprint.knowledge_quotas.len());

    for quota in &blueprint.knowledge_quotas {
        let mut pool: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| !used.contains(c.stable_id.as_str()))
            .filter(|(_, c)| matches_path(&c.content.knowledge_points, &quota.path))
            .map(|(index, _)| index)
            .collect();
        pool.sort_by(|&a, &b| {
            candidates[b]
                .quality_score
                .total_cmp(&candidates[a].quality_score)
                .then_with(|| candidates[a].used_count.cmp(&candidates[b].used_count))
                .then_with(|| candidates[a].stable_id.cmp(&candidates[b].stable_id))
        });
        if pool.len() < quota.count {
            return Err(ItemError::BlueprintInfeasible);
        }
        let mut bucket = Vec::with_capacity(quota.count);
        // 锁定题优先占位；不在本桶的锁定题由调用方通过 exclusions 控制。
        for &index in &pool {
            if bucket.len() >= quota.count {
                break;
            }
            if locked_set.contains(candidates[index].stable_id.as_str()) {
                bucket.push(index);
                used.insert(candidates[index].stable_id.as_str());
            }
        }
        for &index in &pool {
            if bucket.len() >= quota.count {
                break;
            }
            if used.contains(candidates[index].stable_id.as_str()) {
                continue;
            }
            bucket.push(index);
            used.insert(candidates[index].stable_id.as_str());
        }
        pools.push(pool);
        buckets.push(bucket);
    }

    let mut rng = DeterministicRng::new(blueprint.seed);
    let mut current_fitness = evaluate(blueprint, candidates, &buckets, target_count);
    for iteration in 0..MAX_ITERATIONS {
        if cancel() {
            return Err(ItemError::Cancelled);
        }
        let bucket_index = rng.index(buckets.len());
        let slot = rng.index(buckets[bucket_index].len());
        let old_index = buckets[bucket_index][slot];
        if locked_set.contains(candidates[old_index].stable_id.as_str()) {
            continue;
        }
        let alternatives: Vec<usize> = pools[bucket_index]
            .iter()
            .copied()
            .filter(|&index| {
                !buckets[bucket_index].contains(&index)
                    && !locked_set.contains(candidates[index].stable_id.as_str())
            })
            .collect();
        if alternatives.is_empty() {
            continue;
        }
        let replacement = alternatives[rng.index(alternatives.len())];
        buckets[bucket_index][slot] = replacement;
        let fitness = evaluate(blueprint, candidates, &buckets, target_count);
        let temperature =
            ACCEPT_WORST_PERCENT * (MAX_ITERATIONS - iteration) as u64 / MAX_ITERATIONS as u64;
        if fitness <= current_fitness || (temperature > 0 && rng.next_u64() % 100 < temperature) {
            current_fitness = fitness;
        } else {
            buckets[bucket_index][slot] = old_index;
        }
    }

    let mut flat: Vec<usize> = buckets.into_iter().flatten().collect();
    flat.sort_by(|&a, &b| {
        let left = &candidates[a];
        let right = &candidates[b];
        type_rank(left.content.item_type)
            .cmp(&type_rank(right.content.item_type))
            .then_with(|| {
                difficulty_rank(left.content.difficulty)
                    .cmp(&difficulty_rank(right.content.difficulty))
            })
            .then_with(|| left.stable_id.cmp(&right.stable_id))
    });

    let weights: Vec<i32> = flat
        .iter()
        .map(|&index| candidates[index].content.score.max(1))
        .collect();
    let scores = allocate_scores(blueprint.total_score, &weights);
    let mut coverage = CoverageReport::default();
    let mut items = Vec::with_capacity(flat.len());
    for (position, &index) in flat.iter().enumerate() {
        let candidate = &candidates[index];
        let knowledge_path = blueprint
            .knowledge_quotas
            .iter()
            .find(|quota| matches_path(&candidate.content.knowledge_points, &quota.path))
            .map(|quota| quota.path.clone())
            .unwrap_or_default();
        *coverage
            .knowledge_hits
            .entry(knowledge_path.clone())
            .or_default() += 1;
        *coverage
            .difficulty_hits
            .entry(difficulty_key(candidate.content.difficulty).to_owned())
            .or_default() += 1;
        *coverage
            .type_hits
            .entry(type_key(candidate.content.item_type).to_owned())
            .or_default() += 1;
        coverage.total_score += scores[position];
        coverage.estimated_minutes += candidate_minutes(candidate);
        items.push(PlannedItem {
            stable_id: candidate.stable_id.clone(),
            blob_hash: candidate.blob_hash.clone(),
            score: scores[position],
            minutes: candidate_minutes(candidate),
            knowledge_path,
            difficulty: candidate.content.difficulty,
            item_type: candidate.content.item_type,
            locked: locked_set.contains(candidate.stable_id.as_str()),
        });
    }

    Ok(PaperPlan {
        items,
        coverage,
        seed: blueprint.seed,
        fitness: current_fitness,
    })
}

/// 手动微调后重算覆盖率与适应度，口径与自动组卷完全一致。
pub fn recompute_plan(
    blueprint: &Blueprint,
    items: &[PlannedItem],
    candidates: &[CandidateItem],
) -> Result<(CoverageReport, f64), ItemError> {
    let mut coverage = CoverageReport::default();
    let mut selected = Vec::with_capacity(items.len());
    for item in items {
        let candidate = candidates
            .iter()
            .find(|candidate| candidate.stable_id == item.stable_id)
            .ok_or(ItemError::NotFound)?;
        selected.push(candidate);
        *coverage
            .knowledge_hits
            .entry(item.knowledge_path.clone())
            .or_default() += 1;
        *coverage
            .difficulty_hits
            .entry(difficulty_key(item.difficulty).to_owned())
            .or_default() += 1;
        *coverage
            .type_hits
            .entry(type_key(item.item_type).to_owned())
            .or_default() += 1;
        coverage.total_score += item.score;
        coverage.estimated_minutes += item.minutes;
    }
    let fitness = evaluate_selection(blueprint, &selected, items.len());
    Ok((coverage, fitness))
}

#[cfg(test)]
mod tests {
    use super::*;
    use item_ports::{DifficultyMix, ItemContent, ItemType, KnowledgeQuota, TypeQuota};

    fn candidate(
        id: &str,
        path: &str,
        difficulty: Difficulty,
        item_type: ItemType,
    ) -> CandidateItem {
        let mut content = ItemContent {
            stem: format!("题干 {id}"),
            answer: "A".to_owned(),
            difficulty,
            item_type,
            score: 5,
            ..ItemContent::default()
        };
        content.knowledge_points = vec![path.to_owned()];
        CandidateItem {
            stable_id: id.to_owned(),
            blob_hash: format!("blob-{id}"),
            content,
            quality_score: 0.8,
            used_count: 0,
            minutes: 5,
        }
    }

    fn blueprint(seed: u64) -> Blueprint {
        Blueprint {
            school_id: "school-1".to_owned(),
            repo_id: "math-g7".to_owned(),
            ref_name: "v2026-autumn".to_owned(),
            knowledge_quotas: vec![
                KnowledgeQuota {
                    path: "一元二次方程".to_owned(),
                    count: 2,
                },
                KnowledgeQuota {
                    path: "圆".to_owned(),
                    count: 2,
                },
            ],
            difficulty_mix: DifficultyMix {
                easy: 2,
                medium: 1,
                hard: 1,
            },
            type_quotas: vec![
                TypeQuota {
                    item_type: ItemType::Choice,
                    count: 3,
                },
                TypeQuota {
                    item_type: ItemType::Fill,
                    count: 1,
                },
            ],
            total_score: 100,
            max_minutes: 90,
            exclusions: Vec::new(),
            seed,
        }
    }

    fn candidates() -> Vec<CandidateItem> {
        let mut result = Vec::new();
        for i in 0..6 {
            result.push(candidate(
                &format!("i{i}"),
                "一元二次方程",
                if i % 2 == 0 {
                    Difficulty::Easy
                } else {
                    Difficulty::Hard
                },
                if i < 4 {
                    ItemType::Choice
                } else {
                    ItemType::Fill
                },
            ));
        }
        for i in 6..12 {
            result.push(candidate(
                &format!("i{i}"),
                "圆",
                if i % 2 == 0 {
                    Difficulty::Medium
                } else {
                    Difficulty::Hard
                },
                if i < 10 {
                    ItemType::Choice
                } else {
                    ItemType::Fill
                },
            ));
        }
        result
    }

    #[test]
    fn same_seed_produces_identical_plan() {
        let bp = blueprint(42);
        let pool = candidates();
        let a = generate_plan(&bp, &pool, &[], &|| false).unwrap();
        let b = generate_plan(&bp, &pool, &[], &|| false).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.items.len(), 4);
        assert_eq!(a.coverage.total_score, 100);
    }

    #[test]
    fn different_seeds_may_reorder_candidates() {
        let pool = candidates();
        let a = generate_plan(&blueprint(1), &pool, &[], &|| false).unwrap();
        let b = generate_plan(&blueprint(999), &pool, &[], &|| false).unwrap();
        assert_ne!(
            a.items
                .iter()
                .map(|i| i.stable_id.clone())
                .collect::<Vec<_>>(),
            b.items
                .iter()
                .map(|i| i.stable_id.clone())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn locked_item_is_kept() {
        let bp = blueprint(7);
        let pool = candidates();
        let plan = generate_plan(&bp, &pool, &["i5".to_owned()], &|| false).unwrap();
        assert!(plan
            .items
            .iter()
            .any(|item| item.stable_id == "i5" && item.locked));
    }

    #[test]
    fn cancellation_stops_generation() {
        let err = generate_plan(&blueprint(1), &candidates(), &[], &|| true).unwrap_err();
        assert_eq!(err, ItemError::Cancelled);
    }

    #[test]
    fn shortage_reports_concrete_reason() {
        let mut bp = blueprint(1);
        bp.knowledge_quotas.truncate(1);
        bp.knowledge_quotas[0].count = 8;
        bp.difficulty_mix = DifficultyMix {
            easy: 4,
            medium: 2,
            hard: 2,
        };
        bp.type_quotas[0].count = 6;
        bp.type_quotas[1].count = 2;
        assert_eq!(
            generate_plan(&bp, &candidates(), &[], &|| false),
            Err(ItemError::BlueprintInfeasible)
        );
        let reasons = diagnose_shortage(&bp, &candidates());
        assert!(reasons[0].contains("一元二次方程"));
        assert!(reasons[0].contains("需要 8 道"));
    }

    #[test]
    fn inconsistent_blueprint_is_invalid_argument() {
        let mut bp = blueprint(1);
        bp.type_quotas[0].count = 1;
        assert_eq!(
            generate_plan(&bp, &candidates(), &[], &|| false),
            Err(ItemError::InvalidArgument)
        );
    }

    #[test]
    fn scores_sum_to_blueprint_total() {
        let plan = generate_plan(&blueprint(11), &candidates(), &[], &|| false).unwrap();
        let sum: i32 = plan.items.iter().map(|item| item.score).sum();
        assert_eq!(sum, 100);
    }
}
