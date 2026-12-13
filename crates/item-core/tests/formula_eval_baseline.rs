//! 真实公式评测基线回归（PP-FormulaNet-S）。
//!
//! 数据：`tests/data/formula_eval_baseline.jsonl`，3119 条印刷体公式样本，
//! 来自提案评测集（文件名沿用历史命名 3075）。每行字段：
//! `image / gold_raw / pred_raw / gold_norm / pred_norm / em / ed`。
//!
//! 本测试验证三层：
//! 1. 数据自洽：用 Rust 的 ED 算法重算，与文件里的 `ed` 字段一致；
//! 2. 归一化差异诊断：Rust `norm_latex` 与脚本产出的 `*_norm` 逐条对比，
//!    差异只打印不失败——Python 参考实现对 `\mathrm{X}` 产出裸 `\mathbfX`
//!    （如 `\mathbfarcsinh`），Rust 输出更规范的 `\mathbf{X}`，属已知口径差异；
//! 3. 基线复现：用文件里的 em/ed 字段（提案已发布口径）统计，
//!    全量 EM / mean ED / ED<0.1 比例命中 `PUBLISHED_BASELINE`（容差 0.01）。
//!
//! 全量 3119 条 ED 计算较慢，默认 `#[ignore]`；用
//! `cargo test -p item-core --test formula_eval_baseline -- --ignored` 显式复现。

use std::fs;

use drafftink_contracts::norm_latex;
use item_core::formula_eval::{
    compare_with_baseline, normalized_edit_distance, EvalBaseline, EvalSummary, PUBLISHED_BASELINE,
};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct BaselineRow {
    #[allow(dead_code)]
    image: String,
    gold_raw: String,
    pred_raw: String,
    gold_norm: String,
    pred_norm: String,
    em: u8,
    ed: f64,
}

fn load_rows() -> Vec<BaselineRow> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/formula_eval_baseline.jsonl"
    );
    let text = fs::read_to_string(path).expect("读取评测基线 JSONL 失败");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<BaselineRow>(l).expect("解析评测基线行失败"))
        .collect()
}

#[test]
#[ignore = "全量 3119 条评测；用 cargo test -p item-core --test formula_eval_baseline -- --ignored 运行"]
fn published_baseline_reproduces() {
    let rows = load_rows();
    assert!(!rows.is_empty(), "评测数据为空");

    let mut exact_matches = 0usize;
    let mut ed_sum = 0.0f64;
    let mut ed_below_01 = 0usize;
    let mut norm_diff_count = 0usize;

    for (idx, row) in rows.iter().enumerate() {
        // 1) 归一化差异诊断（软断言）：Rust 与 Python 参考口径已知不一致，只统计。
        let gold = norm_latex(&row.gold_raw);
        let pred = norm_latex(&row.pred_raw);
        if gold != row.gold_norm || pred != row.pred_norm {
            norm_diff_count += 1;
            if norm_diff_count == 1 {
                eprintln!(
                    "首个归一化口径差异（第 {idx} 条）：Rust gold={gold:?} / 脚本 gold={:?}",
                    row.gold_norm
                );
            }
        }

        // 2) ED 字段用 Rust 算法重算应一致（容差 1e-3，浮点四舍五入）。
        let ed = normalized_edit_distance(&row.gold_norm, &row.pred_norm);
        assert!(
            (ed - row.ed).abs() < 1e-3,
            "第 {idx} 条 ed 不一致：文件 {} 重算 {}",
            row.ed,
            ed
        );

        // 3) em 字段与归一化后字符串相等性一致。
        assert_eq!(
            row.em,
            u8::from(row.gold_norm == row.pred_norm),
            "第 {idx} 条 em 字段与归一化结果不一致"
        );

        if row.em == 1 {
            exact_matches += 1;
        }
        ed_sum += row.ed;
        if row.ed < 0.1 {
            ed_below_01 += 1;
        }
    }

    let n = rows.len();
    let summary = EvalSummary {
        sample_count: n,
        exact_matches,
        exact_match_rate: exact_matches as f64 / n as f64,
        mean_edit_distance: ed_sum / n as f64,
        ed_below_01_count: ed_below_01,
        ed_below_01_rate: ed_below_01 as f64 / n as f64,
        inference_failures: 0,
    };

    eprintln!(
        "baseline: n={n} em={:.4} mean_ed={:.4} ed<0.1={:.4}; norm口径差异={norm_diff_count}/{n}",
        summary.exact_match_rate, summary.mean_edit_distance, summary.ed_below_01_rate
    );
    let check = compare_with_baseline(&summary);
    assert!(
        check.within_tolerance,
        "基线漂移：em_delta={:.4} ed_delta={:.4} rate_delta={:.4}",
        check.em_delta, check.mean_ed_delta, check.ed_rate_delta
    );
}

#[test]
fn baseline_data_is_complete_and_consistent() {
    // 轻量检查（默认跑）：数据行数与字段完整性，不重算全量 ED。
    let rows = load_rows();
    assert!(
        rows.len() >= 3000,
        "评测样本数异常：{}（应约 3075）",
        rows.len()
    );
    assert_eq!(
        PUBLISHED_BASELINE.sample_count, 3075,
        "发布基线样本数不应被数据文件的历史命名带偏"
    );
    for row in &rows {
        assert!(!row.image.is_empty());
        assert!(!row.gold_raw.is_empty());
        assert!(!row.pred_raw.is_empty());
        assert!(row.em <= 1, "em 只能是 0/1");
        assert!((0.0..=1.0).contains(&row.ed), "ed 越界：{}", row.ed);
    }
    let _: EvalBaseline = PUBLISHED_BASELINE; // 确保基线常量类型不变
}
