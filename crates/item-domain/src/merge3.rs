//! 字段级三方合并。题目是结构化 JSON，行级 diff 会产生无意义冲突，
//! 因此按 JSON Pointer 递归合并；同字段不同值才记冲突，绝不静默覆盖。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::canonical::canonical_json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrayStrategy {
    /// 按元素 id 匹配合并，适合选项 / 知识点标签等有稳定标识的数组。
    #[default]
    ById,
    /// 按集合并，适合无顺序、无 id 的标签。
    Set,
    /// 整体视为一个字段，任意分歧即冲突。
    Atomic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeOptions {
    pub array_strategy: ArrayStrategy,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MergeConflict {
    /// JSON Pointer，如 `/analysis` 或 `/options/0/text`。
    pub pointer: String,
    pub base_value: Value,
    pub ours_value: Value,
    pub theirs_value: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MergeOutcome {
    /// 存在冲突时为 None；调用方须逐字段解决后再生成合并 commit。
    pub value: Option<Value>,
    pub conflicts: Vec<MergeConflict>,
}

impl MergeOutcome {
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
    }
}

fn pointer_escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn pointer_unescape(part: &str) -> String {
    part.replace("~1", "/").replace("~0", "~")
}

fn option_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

fn element_id(value: &Value) -> Option<&str> {
    value.get("id")?.as_str()
}

fn merge_array(
    base: &[Value],
    ours: &[Value],
    theirs: &[Value],
    pointer: &str,
    options: &MergeOptions,
    conflicts: &mut Vec<MergeConflict>,
) -> Option<Value> {
    match options.array_strategy {
        ArrayStrategy::Atomic => {
            // 相等情形已在 merge_node 前置处理，走到这里说明同字段分歧。
            conflicts.push(MergeConflict {
                pointer: pointer.to_owned(),
                base_value: Value::Array(base.to_vec()),
                ours_value: Value::Array(ours.to_vec()),
                theirs_value: Value::Array(theirs.to_vec()),
            });
            None
        }
        ArrayStrategy::Set => {
            let mut result: Vec<Value> = Vec::new();
            let mut seen: BTreeSet<Vec<u8>> = BTreeSet::new();
            for value in ours.iter().chain(theirs.iter()) {
                if seen.insert(canonical_json(value)) {
                    result.push(value.clone());
                }
            }
            Some(Value::Array(result))
        }
        ArrayStrategy::ById => {
            let all_have_id = ours
                .iter()
                .chain(theirs.iter())
                .all(|v| element_id(v).is_some());
            if !all_have_id {
                // 无法按 id 配对时退化为集合合并，避免按位置静默覆盖。
                return merge_array(
                    base,
                    ours,
                    theirs,
                    pointer,
                    &MergeOptions {
                        array_strategy: ArrayStrategy::Set,
                    },
                    conflicts,
                );
            }
            let mut result: Vec<Value> = Vec::with_capacity(ours.len() + theirs.len());
            let mut used: BTreeSet<String> = BTreeSet::new();
            for (ours_index, our_value) in ours.iter().enumerate() {
                let id = element_id(our_value).unwrap_or_default().to_owned();
                used.insert(id.clone());
                let base_value = base.iter().find(|v| element_id(v) == Some(id.as_str()));
                let theirs_value = theirs.iter().find(|v| element_id(v) == Some(id.as_str()));
                let child_pointer = format!("{pointer}/{ours_index}");
                let merged = merge_node(
                    base_value,
                    Some(our_value),
                    theirs_value,
                    &child_pointer,
                    options,
                    conflicts,
                );
                if let Some(value) = merged {
                    result.push(value);
                }
            }
            for (theirs_index, their_value) in theirs.iter().enumerate() {
                let id = element_id(their_value).unwrap_or_default();
                if used.contains(id) {
                    continue;
                }
                let base_value = base.iter().find(|v| element_id(v) == Some(id));
                let child_pointer = format!("{pointer}/{theirs_index}");
                let merged = merge_node(
                    base_value,
                    None,
                    Some(their_value),
                    &child_pointer,
                    options,
                    conflicts,
                );
                if let Some(value) = merged {
                    result.push(value);
                }
            }
            Some(Value::Array(result))
        }
    }
}

fn merge_node(
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    pointer: &str,
    options: &MergeOptions,
    conflicts: &mut Vec<MergeConflict>,
) -> Option<Value> {
    // 两侧相同 / 单侧改动：直接采纳，不产生冲突。
    if option_eq(ours, theirs) {
        return ours.cloned();
    }
    if option_eq(base, ours) {
        return theirs.cloned();
    }
    if option_eq(base, theirs) {
        return ours.cloned();
    }

    match (ours, theirs) {
        (Some(Value::Object(our_map)), Some(Value::Object(their_map))) => {
            let base_map = match base {
                Some(Value::Object(map)) => Some(map),
                _ => None,
            };
            let mut keys: BTreeSet<&String> = our_map.keys().chain(their_map.keys()).collect();
            if let Some(map) = base_map {
                keys.extend(map.keys());
            }
            let mut merged = Map::new();
            for key in keys {
                let child_pointer = format!("{pointer}/{}", pointer_escape(key));
                let merged_value = merge_node(
                    base_map.and_then(|map| map.get(key)),
                    our_map.get(key),
                    their_map.get(key),
                    &child_pointer,
                    options,
                    conflicts,
                );
                if let Some(value) = merged_value {
                    merged.insert(key.clone(), value);
                }
            }
            Some(Value::Object(merged))
        }
        (Some(Value::Array(our_array)), Some(Value::Array(their_array))) => {
            let base_array = match base {
                Some(Value::Array(array)) => array.as_slice(),
                _ => &[],
            };
            merge_array(
                base_array,
                our_array,
                their_array,
                pointer,
                options,
                conflicts,
            )
        }
        _ => {
            conflicts.push(MergeConflict {
                pointer: pointer.to_owned(),
                base_value: base.cloned().unwrap_or(Value::Null),
                ours_value: ours.cloned().unwrap_or(Value::Null),
                theirs_value: theirs.cloned().unwrap_or(Value::Null),
            });
            None
        }
    }
}

pub fn merge3(base: &Value, ours: &Value, theirs: &Value, options: &MergeOptions) -> MergeOutcome {
    let mut conflicts = Vec::new();
    let value = merge_node(
        Some(base),
        Some(ours),
        Some(theirs),
        "",
        options,
        &mut conflicts,
    );
    conflicts.sort_by(|a, b| a.pointer.cmp(&b.pointer));
    conflicts.dedup_by(|a, b| a.pointer == b.pointer);
    // 有冲突时对外不暴露半成品：必须逐字段决议后重新组装。
    let value = if conflicts.is_empty() { value } else { None };
    MergeOutcome { value, conflicts }
}

fn set_pointer_inner(cursor: &mut Value, parts: &[String], value: Value) {
    if parts.is_empty() {
        *cursor = value;
        return;
    }
    if !matches!(cursor, Value::Object(_) | Value::Array(_)) {
        *cursor = if parts[0].parse::<usize>().is_ok() {
            Value::Array(Vec::new())
        } else {
            Value::Object(Map::new())
        };
    }
    match cursor {
        Value::Object(map) => {
            if parts.len() == 1 {
                map.insert(parts[0].clone(), value);
            } else {
                let child = map
                    .entry(parts[0].clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                set_pointer_inner(child, &parts[1..], value);
            }
        }
        Value::Array(array) => {
            let Ok(position) = parts[0].parse::<usize>() else {
                return;
            };
            if parts.len() == 1 {
                if position < array.len() {
                    array[position] = value;
                }
            } else if position < array.len() {
                set_pointer_inner(&mut array[position], &parts[1..], value);
            }
        }
        _ => unreachable!("非容器已在上文转换"),
    }
}

fn set_pointer(root: &mut Value, pointer: &str, value: Value) {
    let parts: Vec<String> = pointer.split('/').skip(1).map(pointer_unescape).collect();
    set_pointer_inner(root, &parts, value);
}

/// 用人工选择的冲突值生成最终结果；任一冲突缺少决议则返回 None。
pub fn resolve(outcome: &MergeOutcome, resolutions: &BTreeMap<String, Value>) -> Option<Value> {
    let mut root = outcome.value.clone().unwrap_or(Value::Null);
    for conflict in &outcome.conflicts {
        let value = resolutions.get(&conflict.pointer)?;
        set_pointer(&mut root, &conflict.pointer, value.clone());
    }
    Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn json(input: &str) -> Value {
        serde_json::from_str(input).unwrap()
    }

    #[test]
    fn different_fields_on_both_sides_are_both_kept() {
        let base = json(r#"{"stem":"原题","analysis":"原解析","score":5}"#);
        let ours = json(r#"{"stem":"改题干","analysis":"原解析","score":5}"#);
        let theirs = json(r#"{"stem":"原题","analysis":"改解析","score":5}"#);
        let outcome = merge3(&base, &ours, &theirs, &MergeOptions::default());
        assert!(outcome.is_clean());
        let merged = outcome.value.as_ref().unwrap();
        assert_eq!(merged["stem"], "改题干");
        assert_eq!(merged["analysis"], "改解析");
    }

    #[test]
    fn same_field_change_applied_once() {
        let base = json(r#"{"score":5}"#);
        let ours = json(r#"{"score":6}"#);
        let theirs = json(r#"{"score":6}"#);
        let outcome = merge3(&base, &ours, &theirs, &MergeOptions::default());
        assert!(outcome.is_clean());
        assert_eq!(outcome.value.unwrap()["score"], 6);
    }

    #[test]
    fn same_field_conflict_records_pointer_and_three_values() {
        let base = json(r#"{"stem":"原题"}"#);
        let ours = json(r#"{"stem":"A版"}"#);
        let theirs = json(r#"{"stem":"B版"}"#);
        let outcome = merge3(&base, &ours, &theirs, &MergeOptions::default());
        assert!(!outcome.is_clean());
        assert_eq!(outcome.value, None);
        assert_eq!(outcome.conflicts.len(), 1);
        let conflict = &outcome.conflicts[0];
        assert_eq!(conflict.pointer, "/stem");
        assert_eq!(conflict.base_value, "原题");
        assert_eq!(conflict.ours_value, "A版");
        assert_eq!(conflict.theirs_value, "B版");
    }

    #[test]
    fn nested_pointer_escapes_slash_and_tilde() {
        let base = json(r#"{"extra":{"a/b":{"x":1}}}"#);
        let ours = json(r#"{"extra":{"a/b":{"x":2}}}"#);
        let theirs = json(r#"{"extra":{"a/b":{"x":3}}}"#);
        let outcome = merge3(&base, &ours, &theirs, &MergeOptions::default());
        assert_eq!(outcome.conflicts[0].pointer, "/extra/a~1b/x");
    }

    #[test]
    fn arrays_merge_by_id() {
        let base = json(r#"{"options":[{"id":"A","text":"甲"},{"id":"B","text":"乙"}]}"#);
        let ours = json(r#"{"options":[{"id":"A","text":"甲新"},{"id":"B","text":"乙"}]}"#);
        let theirs = json(
            r#"{"options":[{"id":"A","text":"甲"},{"id":"B","text":"乙新"},{"id":"C","text":"丙"}]}"#,
        );
        let outcome = merge3(&base, &ours, &theirs, &MergeOptions::default());
        assert!(outcome.is_clean(), "冲突: {:?}", outcome.conflicts);
        let options = outcome.value.unwrap()["options"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(options.len(), 3);
        assert_eq!(options[0]["text"], "甲新");
        assert_eq!(options[1]["text"], "乙新");
        assert_eq!(options[2]["id"], "C");
    }

    #[test]
    fn arrays_as_set_are_unioned() {
        let base = json(r#"{"tags":["a"]}"#);
        let ours = json(r#"{"tags":["a","b"]}"#);
        let theirs = json(r#"{"tags":["a","c"]}"#);
        let options = MergeOptions {
            array_strategy: ArrayStrategy::Set,
        };
        let outcome = merge3(&base, &ours, &theirs, &options);
        assert!(outcome.is_clean());
        let tags = outcome.value.unwrap()["tags"].clone();
        assert_eq!(tags, json!(["a", "b", "c"]));
    }

    #[test]
    fn atomic_array_conflict_is_explicit() {
        let base = json(r#"{"tags":["a"]}"#);
        let ours = json(r#"{"tags":["b"]}"#);
        let theirs = json(r#"{"tags":["c"]}"#);
        let options = MergeOptions {
            array_strategy: ArrayStrategy::Atomic,
        };
        let outcome = merge3(&base, &ours, &theirs, &options);
        assert!(!outcome.is_clean());
        assert_eq!(outcome.conflicts[0].pointer, "/tags");
    }

    #[test]
    fn delete_vs_modify_is_conflict_not_silent_overwrite() {
        let base = json(r#"{"analysis":"原解析"}"#);
        let ours = json!({});
        let theirs = json(r#"{"analysis":"新解析"}"#);
        let outcome = merge3(&base, &ours, &theirs, &MergeOptions::default());
        assert!(!outcome.is_clean());
        assert_eq!(outcome.conflicts[0].pointer, "/analysis");
        assert_eq!(outcome.conflicts[0].ours_value, Value::Null);
    }

    #[test]
    fn resolution_produces_final_value() {
        let base = json(r#"{"stem":"原题"}"#);
        let ours = json(r#"{"stem":"A版"}"#);
        let theirs = json(r#"{"stem":"B版"}"#);
        let outcome = merge3(&base, &ours, &theirs, &MergeOptions::default());
        let resolutions = BTreeMap::from([("/stem".to_owned(), json!("人工定稿"))]);
        let resolved = resolve(&outcome, &resolutions).unwrap();
        assert_eq!(resolved["stem"], "人工定稿");
        assert!(resolve(&outcome, &BTreeMap::new()).is_none());
    }
}
