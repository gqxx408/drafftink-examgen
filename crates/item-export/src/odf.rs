//! ODF 文本档案打包。公式以 MathML 写入 content.xml；
//! ZIP 内 mimetype 必须是第一个且 STORED 条目，这是 ODF 的硬性要求。

use std::io::{Cursor, Write};

use item_ports::{ExportQuestion, ItemError, PaperPlan};
use sha2::Digest;
use zip::{write::FileOptions, CompressionMethod, ZipArchive, ZipWriter};

use crate::mathml::latex_to_mathml;

/// 导出版本：学生版不含答案与解析；教师版附参考答案与解析。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaperEdition {
    #[default]
    Student,
    Teacher,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportInput<'a> {
    pub paper_id: &'a str,
    pub title: &'a str,
    pub school_id: &'a str,
    pub commit: &'a str,
    pub edition: PaperEdition,
    pub plan: &'a PaperPlan,
    /// 与 `plan.items` 顺序一致；由服务端按 blob_hash 解析后传入。
    pub questions: &'a [ExportQuestion],
    /// ODF 模板（提供 styles.xml / meta.xml）；None 使用内置样式。
    pub template: Option<&'a OdfTemplate>,
}

/// 从既有 .odt 提取的样式与元数据模板。content.xml 始终由本层重新生成。
#[derive(Clone, Debug, PartialEq)]
pub struct OdfTemplate {
    pub styles_xml: String,
    pub meta_xml: String,
}

/// 读取模板档案。只取 styles.xml / meta.xml，绝不复用其中的 content.xml，
/// 避免把旧试卷正文带进新卷。
pub fn read_template(odt: &[u8]) -> Result<OdfTemplate, ItemError> {
    let mut archive = ZipArchive::new(Cursor::new(odt)).map_err(|_| ItemError::InvalidArgument)?;
    let mut template = OdfTemplate {
        styles_xml: String::new(),
        meta_xml: String::new(),
    };
    for (name, target) in [
        ("styles.xml", &mut template.styles_xml),
        ("meta.xml", &mut template.meta_xml),
    ] {
        let mut entry = archive
            .by_name(name)
            .map_err(|_| ItemError::InvalidArgument)?;
        use std::io::Read;
        entry
            .read_to_string(target)
            .map_err(|_| ItemError::InvalidArgument)?;
    }
    Ok(template)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportedDoc {
    pub odt: Vec<u8>,
    pub doc_hash: String,
    pub object_key: String,
}

fn escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// 题干中的 `$...$` 内联公式转 MathML，其余文字按 XML 转义。
fn render_inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('$') {
        out.push_str(&escape(&rest[..start]));
        let after = &rest[start + 1..];
        if let Some(end) = after.find('$') {
            out.push_str(&latex_to_mathml(&after[..end]));
            rest = &after[end + 1..];
        } else {
            out.push_str("&lt;unclosed-formula&gt;");
            rest = after;
            break;
        }
    }
    out.push_str(&escape(rest));
    out
}

fn content_xml(input: &ExportInput<'_>) -> String {
    let mut body = String::new();
    body.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    body.push_str("<office:document-content ");
    body.push_str("xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" ");
    body.push_str("xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" ");
    body.push_str("xmlns:math=\"http://www.w3.org/1998/Math/MathML\" ");
    body.push_str("office:version=\"1.3\">");
    body.push_str("<office:body><office:text>");

    let edition_label = match input.edition {
        PaperEdition::Student => "（学生版）",
        PaperEdition::Teacher => "（教师版）",
    };
    body.push_str(&format!(
        "<text:h text:outline-level=\"1\">{}{}</text:h>",
        escape(input.title),
        edition_label
    ));
    body.push_str(&format!(
        "<text:p>paperId: {} ｜ commit: {} ｜ seed: {} ｜ schoolId: {}</text:p>",
        escape(input.paper_id),
        escape(input.commit),
        input.plan.seed,
        escape(input.school_id)
    ));
    body.push_str(&format!(
        "<text:p>总分 {} ｜ 预估 {} 分钟 ｜ 题量 {}</text:p>",
        input.plan.coverage.total_score,
        input.plan.coverage.estimated_minutes,
        input.plan.items.len()
    ));

    for (index, (item, question)) in input
        .plan
        .items
        .iter()
        .zip(input.questions.iter())
        .enumerate()
    {
        body.push_str(&format!(
            "<text:p>{}. [{}分] {}",
            index + 1,
            question.score,
            render_inline(&question.stem)
        ));
        body.push_str(&format!(
            "<text:span text:style-name=\"Meta\">（stableId: {}）</text:span></text:p>",
            escape(&question.stable_id)
        ));
        for (option_id, option_text) in &question.options {
            body.push_str(&format!(
                "<text:p text:style-name=\"Option\">{}．{}</text:p>",
                escape(option_id),
                render_inline(option_text)
            ));
        }
        let _ = item; // 顺序由 zip 保证；分值/时长以 question 为准。
    }

    if input.edition == PaperEdition::Teacher {
        // 教师版：逐题给出参考答案与解析；学生版绝不进入此分支。
        body.push_str("<text:h text:outline-level=\"2\">参考答案与解析</text:h>");
        for (index, question) in input.questions.iter().enumerate() {
            body.push_str(&format!(
                "<text:p>{}. {} ｜ {} 分{}</text:p>",
                index + 1,
                render_inline(&question.answer),
                question.score,
                if question.analysis.trim().is_empty() {
                    String::new()
                } else {
                    format!(" ｜ 解析：{}", render_inline(&question.analysis))
                }
            ));
        }
    }

    body.push_str("<text:h text:outline-level=\"2\">答题卡</text:h>");
    for (index, question) in input.questions.iter().enumerate() {
        let answer_cell = match input.edition {
            PaperEdition::Student => "________".to_owned(),
            PaperEdition::Teacher => render_inline(&question.answer),
        };
        body.push_str(&format!(
            "<text:p>{}. 答案：{} ｜ 用时 {} 分钟</text:p>",
            index + 1,
            answer_cell,
            question.minutes
        ));
    }

    body.push_str("<text:h text:outline-level=\"2\">组卷报告</text:h>");
    for (path, count) in &input.plan.coverage.knowledge_hits {
        body.push_str(&format!(
            "<text:p>知识点覆盖 {}：{} 题</text:p>",
            escape(path),
            count
        ));
    }
    for (difficulty, count) in &input.plan.coverage.difficulty_hits {
        body.push_str(&format!(
            "<text:p>难度 {}：{} 题</text:p>",
            escape(difficulty),
            count
        ));
    }
    for (item_type, count) in &input.plan.coverage.type_hits {
        body.push_str(&format!(
            "<text:p>题型 {}：{} 题</text:p>",
            escape(item_type),
            count
        ));
    }
    body.push_str(&format!(
        "<text:p>适应度 {:.4} ｜ 来源 commit {}</text:p>",
        input.plan.fitness,
        escape(input.commit)
    ));

    body.push_str("</office:text></office:body></office:document-content>");
    body
}

fn styles_xml() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
     <office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
     xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
     xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
     office:version=\"1.3\"><office:styles>\
     <style:style style:name=\"Meta\" style:family=\"text\">\
     <style:text-properties fo:font-size=\"9pt\"/></style:style>\
     <style:style style:name=\"Option\" style:family=\"paragraph\">\
     <style:paragraph-properties fo:margin-left=\"1cm\"/></style:style>\
     </office:styles></office:document-styles>"
}

fn meta_xml() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
     <office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
     xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" office:version=\"1.3\">\
     <office:meta><meta:generator>drafftink-sharing item-export</meta:generator></office:meta>\
     </office:document-meta>"
}

fn manifest_xml() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
     <manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" \
     manifest:version=\"1.3\">\
     <manifest:file-entry manifest:full-path=\"/\" \
     manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>\
     <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
     <manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>\
     <manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"text/xml\"/>\
     </manifest:manifest>"
}

pub fn export_odt(input: &ExportInput<'_>) -> Result<ExportedDoc, ItemError> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        zip.start_file::<&str, ()>(
            "mimetype",
            FileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(|_| ItemError::Internal)?;
        zip.write_all(b"application/vnd.oasis.opendocument.text")
            .map_err(|_| ItemError::Internal)?;
        let (styles, meta) = match input.template {
            Some(template) => (template.styles_xml.clone(), template.meta_xml.clone()),
            None => (styles_xml().to_owned(), meta_xml().to_owned()),
        };
        for (name, content) in [
            ("content.xml", content_xml(input)),
            ("styles.xml", styles),
            ("meta.xml", meta),
            ("META-INF/manifest.xml", manifest_xml().to_owned()),
        ] {
            zip.start_file::<&str, ()>(name, FileOptions::default())
                .map_err(|_| ItemError::Internal)?;
            zip.write_all(content.as_bytes())
                .map_err(|_| ItemError::Internal)?;
        }
        zip.finish().map_err(|_| ItemError::Internal)?;
    }
    let odt = cursor.into_inner();
    let doc_hash = sha2::Sha256::digest(&odt);
    let hash = hex::encode(doc_hash);
    let object_key = format!("papers/{}/{}/{}.odt", input.school_id, &hash[..2], hash);
    Ok(ExportedDoc {
        odt,
        doc_hash: hash,
        object_key,
    })
}

/// 验收 helper：从归档里直接读出 content.xml，公式与正文都可被脚本解析。
pub fn read_content_xml(odt: &[u8]) -> Result<String, ItemError> {
    let mut archive = ZipArchive::new(Cursor::new(odt)).map_err(|_| ItemError::InvalidArgument)?;
    let mut entry = archive
        .by_name("content.xml")
        .map_err(|_| ItemError::InvalidArgument)?;
    let mut xml = String::new();
    use std::io::Read;
    entry
        .read_to_string(&mut xml)
        .map_err(|_| ItemError::InvalidArgument)?;
    Ok(xml)
}

#[cfg(test)]
mod tests {
    use super::*;
    use item_ports::{CoverageReport, Difficulty, ItemType, PaperPlan, PlannedItem};

    fn sample_plan() -> PaperPlan {
        PaperPlan {
            items: vec![PlannedItem {
                stable_id: "i1".to_owned(),
                blob_hash: "blob-1".to_owned(),
                score: 100,
                minutes: 90,
                knowledge_path: "一元二次方程".to_owned(),
                difficulty: Difficulty::Medium,
                item_type: ItemType::Choice,
                locked: false,
            }],
            coverage: CoverageReport {
                knowledge_hits: [("一元二次方程".to_owned(), 1usize)].into_iter().collect(),
                difficulty_hits: [("medium".to_owned(), 1usize)].into_iter().collect(),
                type_hits: [("choice".to_owned(), 1usize)].into_iter().collect(),
                total_score: 100,
                estimated_minutes: 90,
            },
            seed: 42,
            fitness: 0.125,
        }
    }

    fn sample_question() -> ExportQuestion {
        ExportQuestion {
            stable_id: "i1".to_owned(),
            stem: r"求 $\frac{a}{b}$ 的值".to_owned(),
            answer: "A".to_owned(),
            analysis: "由韦达定理可得".to_owned(),
            options: vec![("A".to_owned(), r"$\alpha$".to_owned())],
            score: 100,
            minutes: 90,
        }
    }

    fn sample_input<'a>(plan: &'a PaperPlan, questions: &'a [ExportQuestion]) -> ExportInput<'a> {
        ExportInput {
            paper_id: "paper-1",
            title: "七年级数学期中试卷",
            school_id: "school-1",
            commit: "commit-1",
            edition: PaperEdition::Student,
            plan,
            questions,
            template: None,
        }
    }

    #[test]
    fn odt_has_mimetype_first_and_stored() {
        let plan = sample_plan();
        let questions = vec![sample_question()];
        let doc = export_odt(&sample_input(&plan, &questions)).unwrap();
        let mut archive = ZipArchive::new(Cursor::new(doc.odt.as_slice())).unwrap();
        assert_eq!(archive.by_index(0).unwrap().name(), "mimetype");
        assert_eq!(
            archive.by_index(0).unwrap().compression(),
            CompressionMethod::Stored
        );
    }

    #[test]
    fn content_xml_is_parseable_and_contains_mathml() {
        let plan = sample_plan();
        let questions = vec![sample_question()];
        let doc = export_odt(&sample_input(&plan, &questions)).unwrap();
        let xml = read_content_xml(&doc.odt).unwrap();
        assert!(xml.contains("七年级数学期中试卷"));
        assert!(xml.contains("<math:math"));
        assert!(xml.contains("<mfrac>"));
        assert!(xml.contains("答题卡"));
        assert!(xml.contains("组卷报告"));
        assert!(xml.contains("paper-1"));
        assert!(xml.contains("seed: 42"));
    }

    #[test]
    fn doc_hash_is_deterministic_and_content_bound() {
        let plan = sample_plan();
        let questions = vec![sample_question()];
        let a = export_odt(&sample_input(&plan, &questions)).unwrap();
        let b = export_odt(&sample_input(&plan, &questions)).unwrap();
        assert_eq!(a.doc_hash, b.doc_hash);
        assert_eq!(a.doc_hash.len(), 64);

        let mut changed = questions.clone();
        changed[0].stem = "另一道题".to_owned();
        let c = export_odt(&sample_input(&plan, &changed)).unwrap();
        assert_ne!(a.doc_hash, c.doc_hash);
    }

    #[test]
    fn template_supplies_styles_but_never_old_content() {
        let plan = sample_plan();
        let questions = vec![sample_question()];
        let base = export_odt(&sample_input(&plan, &questions)).unwrap();
        let template = read_template(&base.odt).unwrap();
        let mut custom = template;
        custom.styles_xml = custom.styles_xml.replace("9pt", "12pt");

        let mut input = sample_input(&plan, &questions);
        input.template = Some(&custom);
        let exported = export_odt(&input).unwrap();
        let content = read_content_xml(&exported.odt).unwrap();
        assert!(content.contains("七年级数学期中试卷"));

        let mut archive = ZipArchive::new(Cursor::new(exported.odt.as_slice())).unwrap();
        let mut styles = String::new();
        use std::io::Read;
        archive
            .by_name("styles.xml")
            .unwrap()
            .read_to_string(&mut styles)
            .unwrap();
        assert!(styles.contains("12pt"));
        assert!(!styles.contains("9pt"));
    }

    #[test]
    fn unclosed_formula_is_marked_not_silently_dropped() {
        let rendered = render_inline("题干 $未闭合");
        assert!(rendered.contains("unclosed-formula"));
    }

    #[test]
    fn student_edition_never_leaks_answer_or_analysis() {
        let plan = sample_plan();
        let questions = vec![sample_question()];
        let doc = export_odt(&sample_input(&plan, &questions)).unwrap();
        let xml = read_content_xml(&doc.odt).unwrap();
        assert!(xml.contains("学生版"));
        assert!(!xml.contains("参考答案与解析"));
        assert!(!xml.contains("由韦达定理可得"), "学生版不得泄露解析");
        assert!(xml.contains("答案：________"), "学生版答题卡留空");
    }

    #[test]
    fn teacher_edition_includes_answer_analysis_and_distinct_hash() {
        let plan = sample_plan();
        let questions = vec![sample_question()];
        let student = export_odt(&sample_input(&plan, &questions)).unwrap();
        let mut teacher_input = sample_input(&plan, &questions);
        teacher_input.edition = PaperEdition::Teacher;
        let teacher = export_odt(&teacher_input).unwrap();

        let xml = read_content_xml(&teacher.odt).unwrap();
        assert!(xml.contains("教师版"));
        assert!(xml.contains("参考答案与解析"));
        assert!(xml.contains("由韦达定理可得"));
        assert!(xml.contains("答案：A"), "教师版答题卡给出答案");
        assert_ne!(student.doc_hash, teacher.doc_hash, "两版内容不同则哈希必须不同");
    }
}
