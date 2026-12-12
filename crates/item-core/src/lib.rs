//! # item-core
//!
//! 业务编排层：改题、提交、合并、组卷、公式入库。
//! 依赖 ports traits 与 domain 纯函数，零 FFI、零具体存储 / 网络实现。

pub mod event_service;
pub mod formula_eval;
pub mod formula_service;
pub mod item_service;
pub mod paper_service;
pub mod security_service;

pub use item_domain::{
    ancestor_paths, child_path, refine_plan, subtree_paths, validate_blueprint,
    validate_blueprint_paths, validate_tree,
};

pub use event_service::EventService;
pub use formula_eval::{
    compare_with_baseline, evaluate_pair, evaluate_samples, normalized_edit_distance,
    BaselineCheck, EvalBaseline, EvalSample, EvalSummary, ReviewTier, PUBLISHED_BASELINE,
};
pub use formula_service::{
    find_formula_slots, is_placeholder, normalize, reviewed_asset, FORMULA_PLACEHOLDER,
};
pub use item_service::ItemService;
pub use paper_service::PaperService;
pub use security_service::{AuditService, L3Service, ReviewService, ReviewStatus};
