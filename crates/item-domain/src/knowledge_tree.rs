//! 多级知识点树规则。纯函数：输入节点切片，输出校验结果与路径集合。
//! path 用 `/` 分隔，与 KnowledgeQuota.path 及 CandidateItem.knowledge_points 一致。

use std::collections::{BTreeMap, BTreeSet};

use item_ports::{Blueprint, ItemError, KnowledgeNode};

pub const PATH_SEP: char = '/';

fn normalize_label(label: &str) -> Result<&str, ItemError> {
    let trimmed = label.trim();
    if trimmed.is_empty() || trimmed.contains(PATH_SEP) {
        return Err(ItemError::InvalidArgument);
    }
    Ok(trimmed)
}

/// 由父路径与标签推导子路径；根节点 parent 为 None。
pub fn child_path(parent: Option<&str>, label: &str) -> Result<String, ItemError> {
    let label = normalize_label(label)?;
    Ok(match parent {
        Some(parent) if !parent.trim().is_empty() => format!("{parent}{PATH_SEP}{label}"),
        _ => label.to_owned(),
    })
}

/// 校验一棵（或一片森林）：ID/path 唯一、parent 存在且同校、path 与 parent+label 一致、无环。
pub fn validate_tree(nodes: &[KnowledgeNode]) -> Result<(), ItemError> {
    let mut by_id: BTreeMap<&str, &KnowledgeNode> = BTreeMap::new();
    let mut paths: BTreeSet<&str> = BTreeSet::new();
    for node in nodes {
        if node.node_id.is_empty() || node.label.is_empty() || node.path.is_empty() {
            return Err(ItemError::InvalidArgument);
        }
        normalize_label(&node.label)?;
        if by_id.insert(&node.node_id, node).is_some() || !paths.insert(&node.path) {
            return Err(ItemError::InvalidArgument);
        }
    }

    for node in nodes {
        let Some(parent_id) = node.parent_id.as_deref() else {
            continue;
        };
        let parent = by_id.get(parent_id).ok_or(ItemError::InvalidArgument)?;
        if parent.school_id != node.school_id {
            return Err(ItemError::ScopeDenied);
        }
        if child_path(Some(&parent.path), &node.label)? != node.path {
            return Err(ItemError::InvalidArgument);
        }
        // 沿 parent 链上行；超过节点数即存在环。
        let mut cursor = parent_id;
        for _ in 0..=nodes.len() {
            if cursor == node.node_id {
                return Err(ItemError::InvalidArgument);
            }
            match by_id
                .get(cursor)
                .and_then(|current| current.parent_id.as_deref())
            {
                Some(next) => cursor = next,
                None => break,
            }
        }
    }
    Ok(())
}

/// root 及其所有后代路径（含自身）。
pub fn subtree_paths(nodes: &[KnowledgeNode], root: &str) -> Vec<String> {
    let prefix = format!("{root}{PATH_SEP}");
    let mut paths: Vec<String> = nodes
        .iter()
        .map(|node| node.path.as_str())
        .filter(|path| *path == root || path.starts_with(&prefix))
        .map(str::to_owned)
        .collect();
    paths.sort();
    paths
}

/// 从根到 parent 的各级路径（不含 path 自身）。
pub fn ancestor_paths(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split(PATH_SEP).collect();
    if parts.len() <= 1 {
        return Vec::new();
    }
    let mut prefix = String::new();
    let mut ancestors = Vec::with_capacity(parts.len() - 1);
    for part in &parts[..parts.len() - 1] {
        if !prefix.is_empty() {
            prefix.push(PATH_SEP);
        }
        prefix.push_str(part);
        ancestors.push(prefix.clone());
    }
    ancestors
}

/// 蓝图引用的知识点路径必须都在树中；树未加载时由调用方决定是否跳过此校验。
pub fn validate_blueprint_paths(
    blueprint: &Blueprint,
    nodes: &[KnowledgeNode],
) -> Result<(), ItemError> {
    let known: BTreeSet<&str> = nodes
        .iter()
        .filter(|node| node.school_id == blueprint.school_id)
        .map(|node| node.path.as_str())
        .collect();
    if blueprint
        .knowledge_quotas
        .iter()
        .all(|quota| known.contains(quota.path.as_str()))
    {
        Ok(())
    } else {
        Err(ItemError::InvalidArgument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, parent: Option<&str>, label: &str, path: &str) -> KnowledgeNode {
        KnowledgeNode {
            school_id: "school-1".to_owned(),
            node_id: id.to_owned(),
            parent_id: parent.map(str::to_owned),
            label: label.to_owned(),
            path: path.to_owned(),
            textbook_tag: None,
            sort_order: 0,
        }
    }

    fn tree() -> Vec<KnowledgeNode> {
        vec![
            node("n1", None, "数学", "数学"),
            node("n2", Some("n1"), "一元二次方程", "数学/一元二次方程"),
            node(
                "n3",
                Some("n2"),
                "根的判别式",
                "数学/一元二次方程/根的判别式",
            ),
            node("n4", Some("n1"), "圆", "数学/圆"),
        ]
    }

    #[test]
    fn child_path_joins_and_rejects_separator() {
        assert_eq!(child_path(Some("数学"), "圆").unwrap(), "数学/圆");
        assert_eq!(child_path(None, "数学").unwrap(), "数学");
        assert_eq!(child_path(Some("数学"), " 圆 ").unwrap(), "数学/圆");
        assert_eq!(
            child_path(Some("数学"), "圆/直径"),
            Err(ItemError::InvalidArgument)
        );
    }

    #[test]
    fn valid_tree_passes() {
        assert_eq!(validate_tree(&tree()), Ok(()));
    }

    #[test]
    fn duplicate_path_and_missing_parent_are_rejected() {
        let mut nodes = tree();
        nodes[3].path = nodes[1].path.clone();
        assert_eq!(validate_tree(&nodes), Err(ItemError::InvalidArgument));

        let mut nodes = tree();
        nodes[1].parent_id = Some("missing".to_owned());
        assert_eq!(validate_tree(&nodes), Err(ItemError::InvalidArgument));
    }

    #[test]
    fn cycle_is_rejected() {
        let mut nodes = tree();
        // n2 -> n3 -> n2：path 也构造一致，专门验证环检测。
        nodes[1].parent_id = Some("n3".to_owned());
        nodes[1].path = "数学/一元二次方程/根的判别式/一元二次方程".to_owned();
        assert_eq!(validate_tree(&nodes), Err(ItemError::InvalidArgument));
    }

    #[test]
    fn cross_school_parent_is_denied() {
        let mut nodes = tree();
        nodes[1].school_id = "school-2".to_owned();
        assert_eq!(validate_tree(&nodes), Err(ItemError::ScopeDenied));
    }

    #[test]
    fn subtree_and_ancestors_are_stable() {
        let nodes = tree();
        assert_eq!(
            subtree_paths(&nodes, "数学/一元二次方程"),
            vec![
                "数学/一元二次方程".to_owned(),
                "数学/一元二次方程/根的判别式".to_owned()
            ]
        );
        assert_eq!(
            ancestor_paths("数学/一元二次方程/根的判别式"),
            vec!["数学".to_owned(), "数学/一元二次方程".to_owned()]
        );
        assert!(ancestor_paths("数学").is_empty());
    }
}
