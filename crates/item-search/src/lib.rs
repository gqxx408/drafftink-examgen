//! # item-search
//!
//! 检索表达式的纯构造器。只做字符串处理，不连库、不取时间、不定义 DTO，
//! 因此既能被 PostgreSQL 适配器使用，也能被客户端用于本地预览。
//! 输入永远作为参数绑定，绝不拼进 SQL 文本。

/// 把用户关键词转成 `to_tsquery('simple', $1)` 的安全参数。
/// 单引号翻倍、反斜杠剔除、词间用 `&`；空串返回 None 表示不做 FTS 过滤。
pub fn build_tsquery(keyword: &str) -> Option<String> {
    let terms: Vec<String> = keyword
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '。' | '、' | ';'))
        .filter_map(|part| {
            let cleaned: String = part
                .chars()
                .filter(|c| *c != '\\' && *c != '\'' && *c != '"' && !c.is_control())
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(format!("'{cleaned}'"))
            }
        })
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" & "))
    }
}

/// trigram 兜底用的首词；中文输入不做分词，交给 pg_trgm 处理。
pub fn first_term(keyword: &str) -> Option<String> {
    keyword
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | '。' | '、' | ';'))
        .find(|part| !part.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_are_anded() {
        assert_eq!(
            build_tsquery("一元 二次方程"),
            Some("'一元' & '二次方程'".to_owned())
        );
    }

    #[test]
    fn quotes_and_backslashes_are_removed() {
        assert_eq!(build_tsquery("a'b\\c"), Some("'abc'".to_owned()));
        let injection = build_tsquery("'; DROP TABLE item; --").unwrap();
        // 每个词各自被两个引号包裹；输入里的引号已剔除，无法闭合后拼接算子。
        assert!(injection.split(" & ").all(|term| {
            term.starts_with('\'') && term.ends_with('\'') && term.matches('\'').count() == 2
        }));
        assert!(injection.contains("DROP"));
    }

    #[test]
    fn empty_keyword_means_no_filter() {
        assert_eq!(build_tsquery("   "), None);
        assert_eq!(build_tsquery("'\"\\"), None);
    }

    #[test]
    fn first_term_skips_punctuation() {
        assert_eq!(first_term("  圆 面积").as_deref(), Some("圆"));
        assert_eq!(first_term("   "), None);
    }
}
