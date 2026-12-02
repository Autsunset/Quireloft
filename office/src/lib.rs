mod format;
mod formula;
mod latex;
mod legacy;
mod package;
mod publication;
mod sheet;
mod sheet_format;
mod word;
mod word_format;

use package::{Archive, Result};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub fn encode_legacy(text: &str, encoding: &str) -> Result<Vec<u8>> {
    let codec = encoding_rs::Encoding::for_label_no_replacement(encoding.as_bytes())
        .ok_or_else(|| format!("不支持的编码 {encoding}"))?;
    let (bytes, _, errors) = codec.encode(text);
    if errors {
        Err(format!(
            "{} 无法表示文档中的部分字符，请选择 UTF-8 等 Unicode 编码。",
            codec.name()
        ))
    } else {
        Ok(bytes.into_owned())
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub fn latex_markdown(text: &str) -> String {
    let converted = latex::to_markdown(text);
    let lines: Vec<_> = (0..converted.map.count)
        .map(|i| converted.map.source_of(i as f64) as usize + 1)
        .collect();
    json!({"markdown":converted.markdown,"lines":lines}).to_string()
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Changes {
    #[serde(default)]
    word: BTreeMap<usize, String>,
    #[serde(default)]
    sheets: sheet::Edits,
    #[serde(default)]
    word_formats: format::WordFormats,
    #[serde(default)]
    paragraphs: BTreeMap<usize, String>,
    #[serde(default)]
    cell_formats: format::CellFormats,
}
enum Document {
    Word(word::Word),
    Excel(sheet::Workbook),
    Publication(publication::Publication),
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct OfficeFile {
    archive: Archive,
    doc: Document,
    legacy: bool,
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl OfficeFile {
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new(bytes: Vec<u8>, extension: &str) -> Result<OfficeFile> {
        let zip = bytes.starts_with(b"PK");
        let (bytes, kind, legacy) = match extension {
            "docx" | "docm" | "dotx" | "dotm" => (bytes, "word", false),
            "xlsx" | "xlsm" | "xltx" | "xltm" | "xlam" => (bytes, "sheet", false),
            "wps" | "wpt" if zip => (bytes, "word", false),
            "et" | "ett" if zip => (bytes, "sheet", false),
            "doc" | "dot" | "wps" | "wpt" => (legacy::doc(bytes)?, "word", true),
            "xls" | "xlt" | "xla" | "et" | "ett" | "ods" | "ots" | "xlsb" => {
                (legacy::spreadsheet(bytes, extension)?, "sheet", true)
            }
            "rtf" => (word::from_text(&publication::rtf(&bytes)?)?, "word", true),
            "ppt" | "pot" | "pps" | "dps" | "dpt" if !zip => {
                let pages = publication::legacy_slides(bytes)?;
                let archive = package::archive(package::new_package::<String>([])?)?;
                return Ok(Self {
                    archive,
                    doc: Document::Publication(pages),
                    legacy: false,
                });
            }
            "fodt" | "fodp" | "fodg" | "fods" => {
                let xml = String::from_utf8(bytes).map_err(|_| "ODF XML 编码无效。")?;
                (
                    package::new_package([("content.xml", xml)])?,
                    "publication",
                    false,
                )
            }
            "odt" | "ott" | "odm" | "odp" | "otp" | "odg" | "otg" | "odf" | "epub" | "pptx"
            | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" | "dps" | "dpt" | "vsdx" | "vsdm"
            | "vstx" | "vstm" | "pages" | "numbers" | "key" | "ofd" | "xps" | "oxps" => {
                (bytes, "publication", false)
            }
            _ => return Err("不支持的 Office 格式。".into()),
        };
        let mut archive = package::archive(bytes)?;
        let doc = match kind {
            "publication" => {
                Document::Publication(publication::Publication::open(&mut archive, extension)?)
            }
            "word" => Document::Word(word::Word::open(&mut archive)?),
            _ => Document::Excel(sheet::Workbook::open(&mut archive)?),
        };
        Ok(Self {
            archive,
            doc,
            legacy,
        })
    }
    pub fn info(&self) -> String {
        match &self.doc {
            Document::Publication(p) => json!({"kind":"publication", "label":p.label, "count":p.pages.len(), "embeddedPdf":p.embedded_pdf}),
            Document::Word(w) => {
                json!({"kind":"word","paper":w.paper,"margins":w.margins,"count":w.blocks.len(),"legacy":self.legacy})
            }
            Document::Excel(b) => json!({"kind":"sheet","sheets":b.names(),"legacy":self.legacy}),
        }
        .to_string()
    }
    pub fn blocks(&self, start: usize, count: usize) -> Result<String> {
        if let Document::Publication(p) = &self.doc {
            let from = start.min(p.pages.len());
            return Ok(json!(
                &p.pages[from..from.saturating_add(count.min(128)).min(p.pages.len())]
            )
            .to_string());
        }
        let Document::Word(w) = &self.doc else {
            return Err("需要 Word 文档。".into());
        };
        let start = start.min(w.blocks.len());
        Ok(
            json!(&w.blocks[start..start.saturating_add(count.min(1000)).min(w.blocks.len())])
                .to_string(),
        )
    }
    pub fn image(&mut self, id: &str) -> Result<Vec<u8>> {
        if let Document::Publication(p) = &self.doc {
            if !p.images.contains(id) {
                return Err("图片不可用。".into());
            }
            return package::bytes(&mut self.archive, id);
        }
        let Document::Word(w) = &self.doc else {
            return Err("需要 Word 文档。".into());
        };
        let file = w.images.get(id).ok_or("图片不可用。")?;
        package::bytes(&mut self.archive, file)
    }
    pub fn viewport(
        &mut self,
        index: usize,
        row: u32,
        col: u32,
        rows: u32,
        cols: u32,
        changes: &str,
    ) -> Result<String> {
        let Document::Excel(book) = &mut self.doc else {
            return Err("需要 Excel 工作簿。".into());
        };
        let changes: Changes = serde_json::from_str(changes).map_err(|e| e.to_string())?;
        Ok(book
            .viewport(
                &mut self.archive,
                &changes.sheets,
                &changes.cell_formats,
                index,
                (row, col),
                (rows, cols),
            )?
            .to_string())
    }
    pub fn search_sheet(&mut self, index: usize, query: &str, changes: &str) -> Result<String> {
        let Document::Excel(book) = &mut self.doc else {
            return Err("需要 Excel 工作簿。".into());
        };
        let changes: Changes = serde_json::from_str(changes).map_err(|e| e.to_string())?;
        Ok(book
            .search(
                &mut self.archive,
                &changes.sheets,
                &changes.cell_formats,
                index,
                query,
            )?
            .to_string())
    }
    pub fn export(&mut self, changes: &str) -> Result<Vec<u8>> {
        if matches!(self.doc, Document::Publication(_)) {
            return Err("此格式为只读预览。".into());
        }
        let changes: Changes = serde_json::from_str(changes).map_err(|e| e.to_string())?;
        if changes
            .word
            .values()
            .chain(changes.sheets.values().flat_map(|cells| cells.values()))
            .any(|v| !package::valid_xml_text(v))
        {
            return Err("修改内容含有 Office XML 无法保存的控制字符。".into());
        }
        if changes.word.is_empty()
            && changes.sheets.values().all(BTreeMap::is_empty)
            && changes.word_formats.is_empty()
            && changes.paragraphs.is_empty()
            && changes.cell_formats.values().all(BTreeMap::is_empty)
        {
            return Ok(self.archive.clone().into_inner().into_inner());
        }
        match &mut self.doc {
            Document::Publication(_) => Err("此格式为只读预览。".into()),
            Document::Word(w) => package::replace_parts(
                &mut self.archive,
                w.write(&changes.word, &changes.word_formats, &changes.paragraphs)?,
                &[],
            ),
            Document::Excel(b) => b.save(&mut self.archive, &changes.sheets, &changes.cell_formats),
        }
    }
}
