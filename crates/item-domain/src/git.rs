//! commit DAG 的纯逻辑：merge-base、变更集应用与反向提交。
//! 这里不访问存储，祖先图由 ports 的 GitStore::ancestors 注入。

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use item_ports::ObjectHash;

fn reachable_depths(
    graph: &HashMap<ObjectHash, Vec<ObjectHash>>,
    start: &str,
) -> HashMap<ObjectHash, usize> {
    let mut seen = HashMap::new();
    let mut queue = VecDeque::new();
    queue.push_back((start.to_owned(), 0usize));
    seen.insert(start.to_owned(), 0);
    while let Some((node, depth)) = queue.pop_front() {
        let Some(parents) = graph.get(&node) else {
            continue;
        };
        for parent in parents {
            if seen.insert(parent.clone(), depth + 1).is_none() {
                queue.push_back((parent.clone(), depth + 1));
            }
        }
    }
    seen
}

/// 最近公共祖先。平局用哈希字典序打破，保证跨端结果一致；无公共祖先返回 None。
pub fn merge_base(
    graph: &HashMap<ObjectHash, Vec<ObjectHash>>,
    ours: &str,
    theirs: &str,
) -> Option<ObjectHash> {
    let ours_depths = reachable_depths(graph, ours);
    let theirs_depths = reachable_depths(graph, theirs);
    ours_depths
        .keys()
        .filter(|hash| theirs_depths.contains_key(*hash))
        .min_by(|a, b| {
            let score_a = ours_depths[a.as_str()] + theirs_depths[a.as_str()];
            let score_b = ours_depths[b.as_str()] + theirs_depths[b.as_str()];
            score_a.cmp(&score_b).then_with(|| a.cmp(b))
        })
        .cloned()
}

/// 变更集：(路径, Some(blob_hash)) 表示写入，None 表示删除。
pub fn apply_changes(
    base: &BTreeMap<ObjectHash, ObjectHash>,
    changes: &[(ObjectHash, Option<ObjectHash>)],
) -> BTreeMap<ObjectHash, ObjectHash> {
    let mut next = base.clone();
    for (path, blob) in changes {
        match blob {
            Some(hash) => {
                next.insert(path.clone(), hash.clone());
            }
            None => {
                next.remove(path);
            }
        }
    }
    next
}

/// revert 的反向 tree：把 `after` 相对 `before` 的改动取反，叠加到当前 tree 上。
/// 不改写历史，只生成新的 tree 与 commit。
pub fn revert_entries(
    current: &BTreeMap<ObjectHash, ObjectHash>,
    before: &BTreeMap<ObjectHash, ObjectHash>,
    after: &BTreeMap<ObjectHash, ObjectHash>,
) -> BTreeMap<ObjectHash, ObjectHash> {
    let mut next = current.clone();
    for (path, old_hash) in before {
        if after.get(path) != Some(old_hash) {
            // 修改或删除 → 恢复为 before 的版本。
            next.insert(path.clone(), old_hash.clone());
        }
    }
    for path in after.keys() {
        if !before.contains_key(path) {
            // 新增 → 撤销。
            next.remove(path);
        }
    }
    next
}

/// 两个 tree 的差异路径集合，供 diff / 组卷报告使用。
pub fn changed_paths(
    left: &BTreeMap<ObjectHash, ObjectHash>,
    right: &BTreeMap<ObjectHash, ObjectHash>,
) -> Vec<ObjectHash> {
    let mut paths: HashSet<&ObjectHash> = left.keys().chain(right.keys()).collect();
    paths.retain(|path| left.get(*path) != right.get(*path));
    let mut result: Vec<ObjectHash> = paths.into_iter().cloned().collect();
    result.sort_unstable();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(edges: &[(&str, &[&str])]) -> HashMap<ObjectHash, Vec<ObjectHash>> {
        edges
            .iter()
            .map(|(node, parents)| {
                (
                    (*node).to_owned(),
                    parents.iter().map(|p| (*p).to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn merge_base_of_diamond_is_common_ancestor() {
        let g = graph(&[
            ("m1", &[]),
            ("ours1", &["m1"]),
            ("theirs1", &["m1"]),
            ("ours2", &["ours1"]),
            ("theirs2", &["theirs1"]),
        ]);
        assert_eq!(merge_base(&g, "ours2", "theirs2").as_deref(), Some("m1"));
    }

    #[test]
    fn merge_base_prefers_nearest_common_ancestor() {
        let g = graph(&[
            ("root", &[]),
            ("base", &["root"]),
            ("ours", &["base"]),
            ("theirs", &["base"]),
        ]);
        assert_eq!(merge_base(&g, "ours", "theirs").as_deref(), Some("base"));
    }

    #[test]
    fn merge_base_without_ancestor_is_none() {
        let g = graph(&[("a1", &["a0"]), ("b1", &["b0"])]);
        assert_eq!(merge_base(&g, "a1", "b1"), None);
    }

    #[test]
    fn apply_changes_writes_and_deletes() {
        let base = BTreeMap::from([
            ("i1".to_owned(), "b1".to_owned()),
            ("i2".to_owned(), "b2".to_owned()),
        ]);
        let next = apply_changes(
            &base,
            &[
                ("i1".to_owned(), Some("b3".to_owned())),
                ("i2".to_owned(), None),
                ("i3".to_owned(), Some("b4".to_owned())),
            ],
        );
        assert_eq!(next.get("i1").map(String::as_str), Some("b3"));
        assert_eq!(next.get("i2"), None);
        assert_eq!(next.get("i3").map(String::as_str), Some("b4"));
        assert_eq!(base.len(), 2, "原 tree 不可变");
    }

    #[test]
    fn revert_restores_modified_and_deleted_and_drops_added() {
        let before = BTreeMap::from([
            ("i1".to_owned(), "old1".to_owned()),
            ("i2".to_owned(), "old2".to_owned()),
        ]);
        let after = BTreeMap::from([
            ("i1".to_owned(), "new1".to_owned()),
            ("i3".to_owned(), "added".to_owned()),
        ]);
        let current = after.clone();
        let reverted = revert_entries(&current, &before, &after);
        assert_eq!(reverted.get("i1").map(String::as_str), Some("old1"));
        assert_eq!(reverted.get("i2").map(String::as_str), Some("old2"));
        assert_eq!(reverted.get("i3"), None);
        assert_eq!(changed_paths(&before, &reverted), Vec::<String>::new());
    }
}
