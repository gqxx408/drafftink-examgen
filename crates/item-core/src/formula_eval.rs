//! 公式三档判定与评测基线框架。
//! 归一化唯一事实来源是 drafftink-contracts::norm_latex；本层只做判定与统计。
//! 真实 3075 条评测数据需随仓库入库后运行，本模块提供可复现的计算口径与合成样本测试。

use drafftink_contracts::norm_latex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReviewTier {
    /// 归一化后完全一致：预勾选“确认无误”，仍由教师确认。
    AutoFilled,
    /// 归一化后 ED < 0.1：标黄建议核对。
    NeedsReview,
    /// ED ≥ 0.1 或推理失败：标红，需手动输入或重新拍照。
    Empty,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Evaluation {
    pub expected: String,
    pub predicted: String,
    pub exact_match: bool,
    pub edit_distance: f64,
    pub tier: ReviewTier,
}

/// 字符级 Levenshtein 距离除以较长串长度，得到 [0,1] 的归一化编辑距离。
pub fn normalized_edit_distance(left: &str, right: &str) -> f64 {
    let a: Vec<char> = left.chars().collect();
    let b: Vec<char> = right.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()] as f64 / a.len().max(b.len()) as f64
}

pub fn classify(exact_match: bool, edit_distance: f64) -> ReviewTier {
    if exact_match {
        ReviewTier::AutoFilled
    } else if edit_distance < 0.1 {
        ReviewTier::NeedsReview
    } else {
        ReviewTier::Empty
    }
}

/// 对一对 LaTeX 先归一化再判定。OCR 草稿未经归一化不参与比较。
pub fn evaluate_pair(expected: &str, predicted: &str) -> Evaluation {
    let expected = norm_latex(expected);
    let predicted = norm_latex(predicted);
    let exact_match = expected == predicted;
    let edit_distance = normalized_edit_distance(&expected, &predicted);
    Evaluation {
        expected,
        predicted,
        exact_match,
        edit_distance,
        tier: classify(exact_match, edit_distance),
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EvalSample {
    pub sample_id: String,
    pub expected: String,
    /// None 表示推理失败；计入总数但不计 EM / ED。
    pub predicted: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EvalSummary {
    pub sample_count: usize,
    pub exact_matches: usize,
    pub exact_match_rate: f64,
    pub mean_edit_distance: f64,
    pub ed_below_01_count: usize,
    pub ed_below_01_rate: f64,
    pub inference_failures: usize,
}

pub fn evaluate_samples(samples: &[EvalSample]) -> EvalSummary {
    let sample_count = samples.len();
    if sample_count == 0 {
        return EvalSummary {
            sample_count: 0,
            exact_matches: 0,
            exact_match_rate: 0.0,
            mean_edit_distance: 0.0,
            ed_below_01_count: 0,
            ed_below_01_rate: 0.0,
            inference_failures: 0,
        };
    }
    let mut exact_matches = 0usize;
    let mut ed_sum = 0.0;
    let mut ed_below_01_count = 0usize;
    let mut inference_failures = 0usize;
    let mut scored = 0usize;
    for sample in samples {
        let Some(predicted) = sample.predicted.as_deref() else {
            inference_failures += 1;
            continue;
        };
        let result = evaluate_pair(&sample.expected, predicted);
        if result.exact_match {
            exact_matches += 1;
        }
        if result.edit_distance < 0.1 {
            ed_below_01_count += 1;
        }
        ed_sum += result.edit_distance;
        scored += 1;
    }
    EvalSummary {
        sample_count,
        exact_matches,
        exact_match_rate: exact_matches as f64 / sample_count as f64,
        mean_edit_distance: if scored == 0 {
            0.0
        } else {
            ed_sum / scored as f64
        },
        ed_below_01_count,
        ed_below_01_rate: ed_below_01_count as f64 / sample_count as f64,
        inference_failures,
    }
}

/// 提案已完成的基线（PP-FormulaNet-S，3075 条印刷体样本）。
pub const PUBLISHED_BASELINE: EvalBaseline = EvalBaseline {
    sample_count: 3075,
    exact_match_rate: 0.4725,
    mean_edit_distance: 0.0712,
    ed_below_01_rate: 0.753,
    inference_failures: 0,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct EvalBaseline {
    pub sample_count: usize,
    pub exact_match_rate: f64,
    pub mean_edit_distance: f64,
    pub ed_below_01_rate: f64,
    pub inference_failures: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct BaselineCheck {
    pub em_delta: f64,
    pub mean_ed_delta: f64,
    pub ed_rate_delta: f64,
    pub within_tolerance: bool,
}

/// 容差 0.01：用于确认评测脚本口径未漂移，而不是替代真实数据入库。
pub fn compare_with_baseline(summary: &EvalSummary) -> BaselineCheck {
    let em_delta = summary.exact_match_rate - PUBLISHED_BASELINE.exact_match_rate;
    let mean_ed_delta = summary.mean_edit_distance - PUBLISHED_BASELINE.mean_edit_distance;
    let ed_rate_delta = summary.ed_below_01_rate - PUBLISHED_BASELINE.ed_below_01_rate;
    BaselineCheck {
        em_delta,
        mean_ed_delta,
        ed_rate_delta,
        within_tolerance: em_delta.abs() <= 0.01
            && mean_ed_delta.abs() <= 0.01
            && ed_rate_delta.abs() <= 0.01
            && summary.inference_failures == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_is_normalized() {
        assert_eq!(normalized_edit_distance("abc", "abc"), 0.0);
        assert_eq!(normalized_edit_distance("abc", "axc"), 1.0 / 3.0);
        assert_eq!(normalized_edit_distance("", "abc"), 1.0);
    }

    #[test]
    fn three_tiers_are_boundary_exact() {
        assert_eq!(classify(true, 0.0), ReviewTier::AutoFilled);
        assert_eq!(classify(false, 0.05), ReviewTier::NeedsReview);
        assert_eq!(classify(false, 0.1), ReviewTier::Empty);
    }

    #[test]
    fn normalization_is_applied_before_comparison() {
        let result = evaluate_pair(r"\frac{ a }{ b }", r"\frac{a}{b}");
        assert!(result.exact_match);
        assert_eq!(result.tier, ReviewTier::AutoFilled);
    }

    #[test]
    fn sample_summary_counts_failures_separately() {
        let samples = vec![
            EvalSample {
                sample_id: "s1".to_owned(),
                expected: r"\alpha".to_owned(),
                predicted: Some(r"\alpha".to_owned()),
            },
            EvalSample {
                sample_id: "s2".to_owned(),
                expected: r"\beta".to_owned(),
                predicted: Some(r"\betaa".to_owned()),
            },
            EvalSample {
                sample_id: "s3".to_owned(),
                expected: "x".to_owned(),
                predicted: None,
            },
        ];
        let summary = evaluate_samples(&samples);
        assert_eq!(summary.sample_count, 3);
        assert_eq!(summary.exact_matches, 1);
        assert_eq!(summary.inference_failures, 1);
        assert!((summary.exact_match_rate - 1.0 / 3.0).abs() < 1e-9);
        assert!(summary.mean_edit_distance > 0.0);
    }

    #[test]
    fn baseline_check_flags_drift_and_inference_failures() {
        let mut summary = EvalSummary {
            sample_count: 100,
            exact_matches: 47,
            exact_match_rate: 0.47,
            mean_edit_distance: 0.071,
            ed_below_01_count: 75,
            ed_below_01_rate: 0.75,
            inference_failures: 0,
        };
        assert!(compare_with_baseline(&summary).within_tolerance);
        summary.inference_failures = 1;
        assert!(!compare_with_baseline(&summary).within_tolerance);
    }
}
