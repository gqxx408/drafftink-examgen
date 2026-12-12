//! 公式资产工作流：归一化复用 contracts 唯一事实来源；OCR 草稿绝不直接入库。

use drafftink_contracts::{norm_latex, FormulaAsset};
use item_ports::{FormulaReview, FormulaSlot, ItemError};

pub const FORMULA_PLACEHOLDER: &str = "$$?$$";

/// OCR 只能产出占位符，不构成真值。
pub fn is_placeholder(latex: &str) -> bool {
    latex.contains(FORMULA_PLACEHOLDER) || latex.trim().is_empty()
}

/// 从 OCR 草稿中定位占位槽；槽位只带来源图引用，不猜 LaTeX。
pub fn find_formula_slots(text: &str, source_image_ref: &str) -> Vec<FormulaSlot> {
    text.matches(FORMULA_PLACEHOLDER)
        .enumerate()
        .map(|(index, _)| FormulaSlot {
            slot_id: format!("slot-{index}"),
            placeholder: FORMULA_PLACEHOLDER.to_owned(),
            source_image_ref: source_image_ref.to_owned(),
            reviewed_asset_id: None,
        })
        .collect()
}

pub fn normalize(input: &str) -> String {
    norm_latex(input)
}

/// 人工确认后才生成 FormulaAsset：缺少 reviewed_by、内容哈希或来源引用一律拒绝。
pub fn reviewed_asset(review: &FormulaReview) -> Result<FormulaAsset, ItemError> {
    if review.reviewed_by.is_empty()
        || review.content_hash.is_empty()
        || review.source_mistake_id.is_empty()
        || review.asset_id.is_empty()
        || is_placeholder(&review.latex)
    {
        return Err(ItemError::FormulaUnreviewed);
    }
    let asset = FormulaAsset {
        asset_id: review.asset_id.clone(),
        latex: normalize(&review.latex),
        svg: review.svg_ref.clone(),
        source_mistake_id: review.source_mistake_id.clone(),
        reviewed_by: review.reviewed_by.clone(),
        content_hash: review.content_hash.clone(),
    };
    if !asset.is_reviewed() {
        return Err(ItemError::FormulaUnreviewed);
    }
    Ok(asset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review() -> FormulaReview {
        FormulaReview {
            asset_id: "asset-1".to_owned(),
            content_hash: "abc".to_owned(),
            latex: r"\frac{ a }{ b }".to_owned(),
            svg_ref: "minio://formula-assets/abc.svg".to_owned(),
            source_mistake_id: "mistake-1".to_owned(),
            reviewed_by: "teacher-1".to_owned(),
        }
    }

    #[test]
    fn reviewed_asset_requires_reviewer() {
        let mut input = review();
        input.reviewed_by.clear();
        assert_eq!(
            reviewed_asset(&input).unwrap_err(),
            ItemError::FormulaUnreviewed
        );
    }

    #[test]
    fn placeholder_cannot_become_asset() {
        let mut input = review();
        input.latex = "$$?$$".to_owned();
        assert_eq!(
            reviewed_asset(&input).unwrap_err(),
            ItemError::FormulaUnreviewed
        );
    }

    #[test]
    fn formula_slots_carry_only_placeholder_and_source() {
        let slots = find_formula_slots("已知 $$?$$ 求 $$?$$ 的值", "minio://img/a.png");
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0].slot_id, "slot-0");
        assert_eq!(slots[1].placeholder, FORMULA_PLACEHOLDER);
        assert_eq!(slots[0].source_image_ref, "minio://img/a.png");
        assert!(slots[0].reviewed_asset_id.is_none());
        assert!(find_formula_slots("无公式", "minio://img/b.png").is_empty());
    }

    #[test]
    fn normalized_latex_is_written_into_asset() {
        let asset = reviewed_asset(&review()).unwrap();
        assert_eq!(asset.latex, r"\frac{a}{b}");
        assert_eq!(asset.svg, "minio://formula-assets/abc.svg");
    }
}
