//! # item-domain
//!
//! 题库领域规则。所有算法都是纯函数：时间、祖先图、候选池由调用方注入，
//! 因此可在 core 层零 I/O 地单测，也可跨端复用同一套哈希与合并口径。

pub mod canonical;
pub mod git;
pub mod knowledge_tree;
pub mod merge3;
pub mod refine;
pub mod solver;

pub use canonical::{compute_commit_hash, compute_tree_hash, content_hash, sha256_hex};
pub use git::{apply_changes, changed_paths, merge_base, revert_entries};
pub use knowledge_tree::{
    ancestor_paths, child_path, subtree_paths, validate_blueprint_paths, validate_tree,
};
pub use merge3::{merge3, resolve, ArrayStrategy, MergeConflict, MergeOptions, MergeOutcome};
pub use refine::refine_plan;
pub use solver::{diagnose_shortage, generate_plan, recompute_plan, validate_blueprint};
