//! Offline conversion. PDF coordinates are points from the upper left.
use anyhow::Context;
mod api;
pub use api::{
    Error, Limit, Options, Progress, Result, convert, convert_bytes, convert_path,
    convert_with_options, parse, parse_with_options,
};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
mod index;
pub use index::{
    AgentIndex, Association, INDEX_VERSION, IndexCounts, IndexFigure, IndexHeading, IndexSource,
    IndexTable, LineRange,
};
mod limits;
#[cfg(feature = "docling")]
pub mod docling;
mod models;
pub use models::{LEARNED_LAYOUT, ModelPaths, Role as ModelRole, model_path, set_model_paths};
mod ocr;
pub use ocr::OcrMode;
mod pdf;
mod xlsxport;
pub use pdf::render_page;
mod model;
mod serialize;
pub use serialize::MarkdownOptions;
mod dochtml;
mod docxport;
mod latexenc;
mod omml;
mod paltiff;
mod pptxport;
mod pyhtml;
mod web;
pub use model::{DoclingDocument, ImageMode, Output};
use sha2::{Digest, Sha256};

#[derive(Default, Debug)]
pub struct Document {
    pub pages: Vec<Page>,
    pub assets: Vec<Asset>,
    pub warnings: Vec<String>,
    name: String,
    kind: String,
    filename: String,
    sha256: [u8; 32],
    image_mode: ImageMode,
    markdown_options: MarkdownOptions,
    strict_docling: bool,
    html_parents: std::collections::HashMap<usize, web::Parent>,
    /// The items Docling's HTML backend builds, used as they are.
    graph: Option<serde_json::Value>,
    pdf_labels: std::collections::HashMap<(usize, usize), pdf::FigureText>,
}
#[derive(Default, Debug)]
pub struct Page {
    pub number: Option<usize>,
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub cells: Vec<Cell>,
    pub furniture_prefix: usize,
    pub bounds: Vec<[f32; 4]>,
    pub blocks: Vec<Block>,
    pub no_text: bool,
    /// The page's text was recognized by OCR.
    pub ocr: bool,
}
#[derive(Debug, Clone)]
pub struct Cell {
    pub text: String,
    pub font: String,
    pub hyperlink: Option<String>,
    pub size: f32,
    pub bbox: [f32; 4],
}
#[derive(Debug)]
pub struct Asset {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}
/// A source table cell. Covered positions use a zero span and are omitted from table_cells.
#[derive(Debug, Clone, Default)]
pub struct RichCell {
    pub runs: Vec<Run>,
    pub height: usize,
    pub width: usize,
}
#[derive(Debug)]
pub enum Block {
    Inline(Vec<Run>),
    RichHeading(usize, Vec<Run>),
    RichList(usize, String, Vec<Run>),
    Furniture(bool, String),
    RichTable(Vec<Vec<RichCell>>, usize),
    Heading(usize, String),
    Text(String),
    Caption(String),
    Footnote(String),
    List {
        depth: usize,
        marker: String,
        text: String,
    },
    Code(String, String),
    Table(Vec<Vec<String>>),
    Picture(usize),
    MissingPicture,
}
fn load(
    kind: &str,
    data: &[u8],
    path: &Path,
    local: bool,
    options: &Options,
) -> anyhow::Result<Document> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document")
        .to_owned();
    let hash: [u8; 32] = Sha256::digest(data).into();
    let mut d = Document {
        name,
        strict_docling: options.strict_docling,
        image_mode: options.image_mode,
        markdown_options: options.markdown(),
        kind: kind.into(),
        filename: path
            .file_name()
            .and_then(|s| s.to_str())
            .map_or_else(|| format!("document.{kind}"), String::from),
        sha256: hash,
        ..Default::default()
    };
    let single = matches!(
        kind,
        "docx" | "html" | "htm" | "md" | "markdown" | "csv" | "tsv"
    );
    if single {
        options.check(Limit::Pages, 1)?
    }
    // A text source that itself holds U+FFFD (a manual page quoting mangled
    // output, say) is text, not a decoding error: decoding is strict, so only
    // character references could add one, and those are checked when the
    // source has none.
    let mut literal = false;
    match kind {
        "pdf" => pdf::read(&mut d, data, options)?,
        "docx" => docxport::read(&mut d, data)?,
        "pptx" => pptxport::read(&mut d, data, options)?,
        "xlsx" => {
            // Cell text comes from XML, so U+FFFD is text, never a decoding error.
            literal = true;
            xlsxport::read(&mut d, data, options)?
        }
        "html" | "htm" => {
            let text = web::decode(data, false)?;
            literal = text.contains(char::REPLACEMENT_CHARACTER);
            d.graph = Some(dochtml::convert(&text));
        }
        "md" | "markdown" => {
            let text = web::decode(data, kind.starts_with('m'))?;
            literal = text.contains(char::REPLACEMENT_CHARACTER);
            web::read(&mut d, &text, kind.starts_with('m'), local.then_some(path))?
        }
        "csv" | "tsv" => {
            let mut s = std::str::from_utf8(data)?.trim_start_matches('\u{feff}');
            literal = s.contains(char::REPLACEMENT_CHARACTER);
            let first = s.lines().next().unwrap_or("");
            let sep = if first.len() == 5 && first.to_ascii_lowercase().starts_with("sep=") {
                s = s.split_once('\n').unwrap_or_default().1;
                first.as_bytes()[4]
            } else if kind == "tsv" {
                b'\t'
            } else {
                (*b"\t;|,")
                    .into_iter()
                    .max_by_key(|c| {
                        csv::ReaderBuilder::new()
                            .delimiter(*c)
                            .from_reader(s.as_bytes())
                            .headers()
                            .map_or(0, |h| h.len())
                    })
                    .unwrap()
            };
            let mut rows = Vec::new();
            let mut width = 0;
            for record in csv::ReaderBuilder::new()
                .has_headers(false)
                .flexible(true)
                .delimiter(sep)
                .from_reader(s.as_bytes())
                .records()
            {
                let record = record?;
                width = width.max(record.len());
                limits::check(
                    Limit::TableCells,
                    width.saturating_mul(rows.len() + 1),
                    limits::CELL_LIMIT,
                )?;
                rows.push(record.iter().map(String::from).collect());
            }
            d.pages.push(Page {
                blocks: if rows.is_empty() {
                    vec![]
                } else {
                    vec![Block::Table(rows)]
                },
                ..Default::default()
            });
        }
        _ => return Err(Error::UnsupportedFormat(kind.to_owned()).into()),
    }
    if !literal {
        d.validate_text()?;
    }
    d.validate_tables()?;
    if single {
        options.completed(1, 1)?
    }
    // Missing pictures occupy an ordinal, even when no asset was written.
    for (ordinal, block) in d
        .pages
        .iter()
        .flat_map(|p| &p.blocks)
        .filter(|b| matches!(b, Block::Picture(_) | Block::MissingPicture))
        .enumerate()
    {
        if let Block::Picture(i) = block {
            let a = &mut d.assets[*i];
            a.path = format!(
                "{}_artifacts/image_{ordinal:06}_{}",
                d.name,
                a.path.rsplit('_').next().unwrap()
            );
        }
    }
    Ok(d)
}
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::new();
    let mut image_end = 0;
    for (i, c) in s.char_indices() {
        if c == '!'
            && s[i..].starts_with("![")
            && let Some((_, url)) = s[i..].lines().next().unwrap().split_once("](")
            && let Some((_, suffix)) = url.split_once(')')
        {
            image_end = i + s[i..].lines().next().unwrap().len() - suffix.len();
        }
        match c {
            '_' if i >= image_end && !s[..i].ends_with('\\') => out += "\\_",
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            _ => out.push(c),
        }
    }
    out
}
pub(crate) fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
impl Document {
    fn picture(&mut self, bytes: &[u8]) -> Block {
        self.image(image::load_from_memory(bytes).ok())
    }
    fn image(&mut self, img: Option<image::DynamicImage>) -> Block {
        let i = self.assets.len();
        if let Some(asset) = img.and_then(|img| Asset::encode(&self.name, i, &img).ok()) {
            self.assets.push(asset);
            Block::Picture(i)
        } else {
            self.warnings
                .push("unavailable or unsupported image".into());
            Block::MissingPicture
        }
    }
}
impl Asset {
    fn encode(stem: &str, i: usize, img: &image::DynamicImage) -> anyhow::Result<Self> {
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png)?;
        let hash: String = Sha256::digest(img.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok(Asset {
            width: img.width(),
            height: img.height(),
            path: format!("{stem}_artifacts/image_{i:06}_{hash}.png"),
            png: png.into_inner(),
        })
    }
}
fn fence(s: &str, min: usize) -> String {
    let longest = s.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(min.max(longest + 1))
}
// The pinned tabulate counts Unicode scalars (including format controls).
// Use Python-style digit separators for alignment only. Never reformat a value.
fn numeric(s: &str) -> bool {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_'
            && (i == 0
                || !bytes[i - 1].is_ascii_digit()
                || !bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            return false;
        }
    }
    s.replace('_', "").parse::<f64>().is_ok()
}
fn table(rows: &[Vec<String>]) -> String {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    if n == 0 {
        return String::new();
    }
    let mut widths = vec![0; n];
    let mut right = vec![true; n];
    let mut present = vec![false; n];
    let mut grid = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut r = vec![String::new(); n];
        for (j, v) in row.iter().enumerate() {
            r[j] = v.trim().replace(['\r', '\n'], " ").replace('|', "&#124;");
            widths[j] = widths[j].max(r[j].chars().count() + if i == 0 { 2 } else { 0 });
            present[j] |= i > 0 && !r[j].is_empty();
            if i > 0 && !r[j].is_empty() && !numeric(&r[j]) {
                right[j] = false
            }
        }
        grid.push(r)
    }
    let mut lines = vec![];
    for (i, r) in grid.iter().enumerate() {
        let mut line = String::from("|");
        for (j, v) in r.iter().enumerate() {
            let w = widths[j];
            line += &if right[j] && present[j] {
                format!(" {v:>w$} |")
            } else {
                format!(" {v:<w$} |")
            }
        }
        lines.push(line);
        if i == 0 {
            lines.push(format!(
                "|{}|",
                widths
                    .iter()
                    .map(|w| "-".repeat(*w + 2))
                    .collect::<Vec<_>>()
                    .join("|")
            ))
        }
    }
    lines.join("\n")
}
