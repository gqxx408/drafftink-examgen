//! # item-export
//!
//! 组卷结果到 ODF 归档的纯转换层：LaTeX → MathML、`content.xml` 渲染、ZIP 打包、
//! `doc_hash` 内容寻址。零 I/O（不写文件、不传网络），字节由调用方落对象存储。

pub mod mathml;
pub mod odf;
pub mod ods;

pub use mathml::latex_to_mathml;
pub use odf::{
    export_odt, read_content_xml, read_template, ExportInput, ExportedDoc, OdfTemplate, PaperEdition,
};
pub use ods::{export_ods, ExportedOds, OdsCell, OdsSheet};
