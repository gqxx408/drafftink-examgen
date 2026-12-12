//! Canonical JSON 与内容寻址。跨端哈希一致的前提：键排序、无空白、数字统一格式。
//! 大文件不进 blob：blob 里只放对象存储的 content_hash 与 MIME。

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

fn canonical_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else if let Some(f) = n.as_f64() {
                // 整数值的浮点统一写成整数，避免 1.0 / 1e0 产生不同哈希。
                if f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 {
                    out.push_str(&(f as i64).to_string());
                } else {
                    out.push_str(&f.to_string());
                }
            }
        }
        Value::String(s) => {
            // 交给 serde_json 处理引号与转义，保证与 JSON 规范一致。
            if let Ok(encoded) = serde_json::to_string(s) {
                out.push_str(&encoded);
            }
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_unstable();
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if let Ok(encoded) = serde_json::to_string(key) {
                    out.push_str(&encoded);
                }
                out.push(':');
                if let Some(value) = map.get(*key) {
                    canonical_value(value, out);
                }
            }
            out.push('}');
        }
    }
}

/// 稳定的 JSON 字节序列。相同语义内容（键顺序 / 空白 / 数字写法不同）得到同一字节串。
pub fn canonical_json(value: &Value) -> Vec<u8> {
    let mut out = String::new();
    canonical_value(value, &mut out);
    out.into_bytes()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn content_hash(value: &Value) -> String {
    sha256_hex(&canonical_json(value))
}

pub fn compute_tree_hash(entries: &BTreeMap<String, String>) -> String {
    let value = Value::Object(
        entries
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect::<Map<_, _>>(),
    );
    content_hash(&value)
}

/// commit 哈希包含 schema 标记、tree、父提交、作者、消息与注入的时间。
pub fn compute_commit_hash(
    tree_hash: &str,
    parent_hashes: &[String],
    author: &str,
    message: &str,
    created_at: DateTime<Utc>,
) -> String {
    let value = serde_json::json!({
        "schema": "item-commit-v1",
        "treeHash": tree_hash,
        "parents": parent_hashes,
        "author": author,
        "message": message,
        "createdAt": created_at.to_rfc3339(),
    });
    content_hash(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn key_order_and_whitespace_do_not_change_hash() {
        let a: Value = serde_json::from_str(r#"{"b":2,"a":{"z":1,"y":2}}"#).unwrap();
        let b: Value = serde_json::from_str("{\"a\": { \"y\": 2, \"z\": 1 }, \"b\": 2}").unwrap();
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(content_hash(&a), content_hash(&b));
    }

    #[test]
    fn numeric_forms_are_normalized() {
        let a: Value = serde_json::from_str(r#"{"n":1.0}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"n":1}"#).unwrap();
        assert_eq!(content_hash(&a), content_hash(&b));
    }

    #[test]
    fn different_content_has_different_hash() {
        let a: Value = serde_json::from_str(r#"{"stem":"a"}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"stem":"b"}"#).unwrap();
        assert_ne!(content_hash(&a), content_hash(&b));
    }

    #[test]
    fn commit_hash_is_deterministic_with_injected_time() {
        let t = Utc.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
        let parents = vec!["p1".to_owned()];
        let a = compute_commit_hash("tree", &parents, "teacher-1", "fix", t);
        let b = compute_commit_hash("tree", &parents, "teacher-1", "fix", t);
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        assert_ne!(
            a,
            compute_commit_hash("tree2", &parents, "teacher-1", "fix", t)
        );
    }
}
