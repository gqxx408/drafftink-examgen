//! ODF 表格（.ods）多 sheet 直出：纯函数，零 I/O。
//! mimetype 必须是 ZIP 第一个 STORED 条目；content.xml 用 table:* 元素，
//! 可被 verify_odf.py 与 LibreOffice 重新解析。LibreOffice 不进生成链路。

use std::io::{Cursor, Write};

use item_ports::ItemError;
use sha2::Digest;
use zip::{write::FileOptions, CompressionMethod, ZipWriter};

#[derive(Clone, Debug, PartialEq)]
pub enum OdsCell {
    Text(String),
    Number(f64),
    /// 百分比（0..1），写入 office:value-type="percentage" 并附可读文本。
    Percent(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct OdsSheet {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<OdsCell>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportedOds {
    pub ods: Vec<u8>,
    pub doc_hash: String,
    pub object_key: String,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn cell_xml(c: &OdsCell) -> String {
    match c {
        OdsCell::Text(t) => format!(
            "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
            esc(t)
        ),
        OdsCell::Number(n) => format!(
            "<table:table-cell office:value-type=\"float\" office:value=\"{n}\"><text:p>{n}</text:p></table:table-cell>",
        ),
        OdsCell::Percent(p) => format!(
            "<table:table-cell office:value-type=\"percentage\" office:value=\"{p}\"><text:p>{:.2}%</text:p></table:table-cell>",
            p * 100.0
        ),
    }
}

fn content_xml(sheets: &[OdsSheet]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <office:document-content \
         xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
         office:version=\"1.3\"><office:body><office:spreadsheet>",
    );
    for sheet in sheets {
        out.push_str(&format!("<table:table table:name=\"{}\">", esc(&sheet.name)));
        out.push_str("<table:table-row>");
        for h in &sheet.headers {
            out.push_str(&format!(
                "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
                esc(h)
            ));
        }
        out.push_str("</table:table-row>");
        for row in &sheet.rows {
            out.push_str("<table:table-row>");
            for cell in row {
                out.push_str(&cell_xml(cell));
            }
            out.push_str("</table:table-row>");
        }
        out.push_str("</table:table>");
    }
    out.push_str("</office:spreadsheet></office:body></office:document-content>");
    out
}

const STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" \
office:version=\"1.3\"><office:styles></office:styles></office:document-styles>";

const META: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" office:version=\"1.3\">\
<office:meta><meta:generator>drafftink-sharing item-export</meta:generator></office:meta>\
</office:document-meta>";

/// 导出多 sheet .ods。sheet 名不得为空；所有内容经 XML 转义。
pub fn export_ods(sheets: &[OdsSheet], school_id: &str) -> Result<ExportedOds, ItemError> {
    if sheets.is_empty() || school_id.trim().is_empty() {
        return Err(ItemError::InvalidArgument);
    }
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        zip.start_file::<&str, ()>(
            "mimetype",
            FileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .map_err(|_| ItemError::Internal)?;
        zip.write_all(b"application/vnd.oasis.opendocument.spreadsheet")
            .map_err(|_| ItemError::Internal)?;

        let manifest = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
            <manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" \
            manifest:version=\"1.3\">\
            <manifest:file-entry manifest:full-path=\"/\" \
            manifest:media-type=\"application/vnd.oasis.opendocument.spreadsheet\"/>\
            <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
            <manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>\
            <manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"text/xml\"/>\
            </manifest:manifest>";
        for (name, content) in [
            ("content.xml", content_xml(sheets)),
            ("styles.xml", STYLES.to_owned()),
            ("meta.xml", META.to_owned()),
            ("META-INF/manifest.xml", manifest.to_owned()),
        ] {
            zip.start_file::<&str, ()>(name, FileOptions::default())
                .map_err(|_| ItemError::Internal)?;
            zip.write_all(content.as_bytes()).map_err(|_| ItemError::Internal)?;
        }
        zip.finish().map_err(|_| ItemError::Internal)?;
    }
    let ods = cursor.into_inner();
    let hash = hex::encode(sha2::Sha256::digest(&ods));
    let object_key = format!("stats/{}/{}/{}.ods", school_id, &hash[..2], hash);
    Ok(ExportedOds { ods, doc_hash: hash, object_key })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use zip::ZipArchive;

    #[test]
    fn ods_has_mimetype_first_stored_and_three_sheets() {
        let sheets = vec![
            OdsSheet {
                name: "item_stat".into(),
                headers: vec!["stableId".into(), "p".into()],
                rows: vec![vec![OdsCell::Text("i-1 <x>".into()), OdsCell::Percent(0.75)]],
            },
            OdsSheet {
                name: "knowledge_mastery".into(),
                headers: vec!["path".into()],
                rows: vec![vec![OdsCell::Text("数学/方程".into())]],
            },
            OdsSheet {
                name: "summary".into(),
                headers: vec!["mean_p".into()],
                rows: vec![vec![OdsCell::Number(0.75)]],
            },
        ];
        let out = export_ods(&sheets, "school-1").unwrap();
        let mut archive = ZipArchive::new(Cursor::new(out.ods.as_slice())).unwrap();
        assert_eq!(archive.len(), 5);
        {
            let mut mt = archive.by_index(0).unwrap();
            assert_eq!(mt.name(), "mimetype");
            assert_eq!(mt.compression(), CompressionMethod::Stored);
            let mut mt_text = String::new();
            mt.read_to_string(&mut mt_text).unwrap();
            assert_eq!(mt_text, "application/vnd.oasis.opendocument.spreadsheet");
        }
        let mut body = String::new();
        archive.by_name("content.xml").unwrap().read_to_string(&mut body).unwrap();
        assert!(body.contains("table:name=\"item_stat\""));
        assert!(body.contains("table:name=\"knowledge_mastery\""));
        assert!(body.contains("table:name=\"summary\""));
        assert!(body.contains("i-1 &lt;x&gt;"), "XML 特殊字符必须转义");
        assert!(body.contains("75.00%"));
    }

    #[test]
    fn empty_sheets_rejected() {
        assert_eq!(export_ods(&[], "school-1").unwrap_err(), ItemError::InvalidArgument);
    }
}
