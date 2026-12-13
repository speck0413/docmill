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
mod web;

#[derive(Default, Debug)]
pub struct Document {
    pub pages: Vec<Page>,
    pub assets: Vec<Asset>,
    pub warnings: Vec<String>,
    name: String,
}
#[derive(Default, Debug)]
pub struct Page {
    pub number: Option<usize>,
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub cells: Vec<Cell>,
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
    pub png: Vec<u8>,
}
/// Inline formatting in text-bearing blocks is already Markdown.
#[derive(Debug)]
pub enum Block {
    Heading(usize, String),
    Text(String),
    Caption(String),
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
pub fn convert(path: impl AsRef<Path>) -> Result<Document> {
    let p = path.as_ref();
    load(
        p.extension().and_then(|s| s.to_str()).unwrap_or_default(),
        &fs::read(p)?,
        Some(p),
    )
    .with_context(|| p.display().to_string())
}
/// Convert in-memory bytes with an extension hint. Local image resolution is disabled.
pub fn parse(ext: &str, data: &[u8]) -> Result<Document> {
    load(ext, data, None)
}
fn load(ext: &str, data: &[u8], path: Option<&Path>) -> Result<Document> {
    let name = path
        .and_then(Path::file_stem)
        .and_then(|x| x.to_str())
        .unwrap_or("document")
        .to_string();
    let mut d = Document {
        name,
        ..Default::default()
    };
    let kind = ext.trim_start_matches('.').to_ascii_lowercase();
    match kind.as_str() {
        "pdf" => pdf::read(&mut d, data)?,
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
            let rows = csv::ReaderBuilder::new()
                .has_headers(false)
                .flexible(true)
                .delimiter(sep)
                .from_reader(s.as_bytes())
                .records()
                .map(|r| r.map(|r| r.iter().map(String::from).collect()))
                .collect::<Result<_, _>>()?;
            d.pages.push(Page {
                blocks: vec![Block::Table(rows)],
                ..Default::default()
            });
        }
        _ => bail!("unsupported extension {ext}"),
    }
    Ok(d)
}
pub(crate) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('_', "\\_")
}
fn uri(s: &str) -> String {
    s.replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('(', "%28")
        .replace(')', "%29")
        .replace('?', "%3F")
}
pub(crate) fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
impl Document {
    fn picture(&mut self, bytes: &[u8]) -> Block {
        self.image(image::load_from_memory(bytes).ok())
    }
    fn image(&mut self, img: Option<image::DynamicImage>) -> Block {
        let mut png = Cursor::new(Vec::new());
        if img.is_none_or(|i| i.write_to(&mut png, image::ImageFormat::Png).is_err()) {
            self.warnings
                .push("unavailable or unsupported image".into());
            return Block::MissingPicture;
        }
        let i = self.assets.len();
        self.assets.push(Asset {
            path: format!("{}_assets/image_{i:06}.png", self.name),
            png: png.into_inner(),
        });
        Block::Picture(i)
    }
    pub fn write(&self, dir: impl AsRef<Path>) -> Result<PathBuf> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir)?;
        for a in &self.assets {
            let p = dir.join(&a.path);
            fs::create_dir_all(p.parent().context("asset path")?)?;
            fs::write(p, &a.png)?;
        }
        let file = dir.join(format!("{}.md", self.name));
        fs::write(&file, self.to_markdown())?;
        Ok(file)
    }
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        for page in &self.pages {
            let mut list = false;
            if let Some(n) = page.number {
                if !out.is_empty() {
                    out.push_str("\n\n")
                }
                out.push_str(&format!("<!-- page: {n} -->"))
            }
            for b in &page.blocks {
                let s = match b {
                    Block::Heading(n, t) => {
                        format!("{} {}", "#".repeat((*n).clamp(1, 6)), words(t))
                    }
                    Block::Text(t) | Block::Caption(t) => t.clone(),
                    Block::List {
                        depth,
                        marker,
                        text,
                    } => format!("{}{marker} {text}", "    ".repeat((*depth).min(64))),
                    Block::Code(lang, t) => {
                        let f = fence(t, 3);
                        format!("{f}{lang}\n{t}\n{f}")
                    }
                    Block::Table(rows) => table(rows),
                    Block::Picture(i) => format!("![Image]({})", uri(&self.assets[*i].path)),
                    Block::MissingPicture => "<!-- image -->".into(),
                };
                if s.is_empty() {
                    continue;
                }
                let next = matches!(b, Block::List { .. });
                if !out.is_empty() {
                    out.push_str(if list && next { "\n" } else { "\n\n" })
                }
                list = next;
                out.push_str(&s);
            }
        }
        out
    }
}
fn fence(s: &str, min: usize) -> String {
    let mut f = "`".repeat(min);
    while s.contains(&f) {
        f.push('`')
    }
    f
}
fn table(rows: &[Vec<String>]) -> String {
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    if n == 0 {
        return String::new();
    }
    let mut widths = vec![0; n];
    let mut right = vec![true; n];
    let mut grid = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut r = vec![String::new(); n];
        for (j, v) in row.iter().enumerate() {
            r[j] = v.trim().replace(['\r', '\n'], " ").replace('|', "&#124;");
            widths[j] = widths[j].max(r[j].chars().count() + if i == 0 { 2 } else { 0 });
            if i > 0 && !r[j].is_empty() && r[j].parse::<f64>().is_err() {
                right[j] = false
            }
        }
        grid.push(r)
    }
    let mut lines = vec![];
    for (i, r) in grid.iter().enumerate() {
        let mut line = String::from("|");
        for (j, v) in r.iter().enumerate() {
            let w = widths[j].max(1);
            line += &if right[j] && rows.len() > 1 {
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
                    .map(|w| "-".repeat((*w).max(1) + 2))
                    .collect::<Vec<_>>()
                    .join("|")
            ))
        }
    }
    lines.join("\n")
}
