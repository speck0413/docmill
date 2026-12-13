//! Offline conversion. PDF coordinates are points from the upper left.
use anyhow::{Context, Result, bail};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
mod office;
mod pdf;
pub use pdf::render_page;
mod model;
mod serialize;
pub use serialize::MarkdownOptions;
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
    hash: u64,
    strict_docling: bool,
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
#[derive(Default, Clone, Copy, Debug)]
pub struct Options {
    /// In PDF, separate small raised numeric runs from surrounding words.
    pub docling_spacing: bool,
    /// Omit extracted figure labels from exports, as in Docling Markdown.
    pub strict_docling: bool,
}
pub fn convert(path: impl AsRef<Path>) -> Result<Document> {
    convert_with_options(path, Options::default())
}
pub fn convert_with_options(path: impl AsRef<Path>, options: Options) -> Result<Document> {
    let p = path.as_ref();
    load(
        p.extension().and_then(|s| s.to_str()).unwrap_or_default(),
        &fs::read(p)?,
        Some(p),
        options,
    )
    .with_context(|| p.display().to_string())
}
/// Convert in-memory bytes with an extension hint. Local image resolution is disabled.
pub fn parse(ext: &str, data: &[u8]) -> Result<Document> {
    parse_with_options(ext, data, Options::default())
}
pub fn parse_with_options(ext: &str, data: &[u8], options: Options) -> Result<Document> {
    load(ext, data, None, options)
}
fn load(ext: &str, data: &[u8], path: Option<&Path>, options: Options) -> Result<Document> {
    let name = path
        .and_then(Path::file_stem)
        .and_then(|x| x.to_str())
        .unwrap_or("document")
        .to_string();
    let mut d = Document {
        name,
        strict_docling: options.strict_docling,
        ..Default::default()
    };
    let kind = ext.trim_start_matches('.').to_ascii_lowercase();
    d.filename = path
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .map_or_else(|| format!("document.{kind}"), String::from);
    d.hash = u64::from_be_bytes(Sha256::digest(data)[24..].try_into().unwrap());
    d.kind = kind.clone();
    match kind.as_str() {
        "pdf" => pdf::read(&mut d, data, options)?,
        "docx" | "pptx" | "xlsx" => office::read(&mut d, data, &kind)?,
        "html" | "htm" | "md" | "markdown" => web::read(
            &mut d,
            std::str::from_utf8(data)?.trim_start_matches('\u{feff}'),
            kind.starts_with('m'),
            path,
        )?,
        "csv" | "tsv" => {
            let mut s = std::str::from_utf8(data)?.trim_start_matches('\u{feff}');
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
            let rows: Vec<Vec<String>> = csv::ReaderBuilder::new()
                .has_headers(false)
                .flexible(true)
                .delimiter(sep)
                .from_reader(s.as_bytes())
                .records()
                .map(|r| r.map(|r| r.iter().map(String::from).collect()))
                .collect::<Result<_, _>>()?;
            d.pages.push(Page {
                blocks: if rows.is_empty() {
                    vec![]
                } else {
                    vec![Block::Table(rows)]
                },
                ..Default::default()
            });
        }
        _ => bail!("unsupported extension {ext}"),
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
    fn encode(stem: &str, i: usize, img: &image::DynamicImage) -> Result<Self> {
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
    let mut f = "`".repeat(min);
    while s.contains(&f) {
        f.push('`')
    }
    f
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
