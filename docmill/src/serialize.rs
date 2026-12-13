//! Markdown and plain text share the same traversal of the Docling graph.
use super::*;
use serde_json::Value as V;
use std::collections::HashSet;
fn array(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn string(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
fn index(v: &V) -> usize {
    v.as_u64().unwrap_or_default() as usize
}
fn destination(url: &str) -> String {
    let mut out = String::new();
    for (i, c) in url.char_indices() {
        if c.is_ascii_control() || " ()<>\"\\".contains(c) {
            out += &format!("%{:02X}", c as u32)
        } else if c == '&'
            && url[i + 1..].split_once(';').is_some_and(|(entity, _)| {
                !entity.is_empty()
                    && entity
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '#')
            })
        {
            out += "&amp;"
        } else {
            out.push(c)
        }
    }
    out
}
fn image_path(uri: &str) -> String {
    let mut s = uri.replace('\\', "/");
    if s.starts_with("//") {
        s = format!("file:{s}")
    } else if s.as_bytes().get(1) == Some(&b':') {
        s = format!("file:///{s}")
    }
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/%:@+,;=$!&'*".contains(&b) {
            out.push(b as char)
        } else {
            out += &format!("%{b:02X}")
        }
    }
    out
}
fn safe(url: &str) -> bool {
    let s = url
        .trim()
        .replace(['\n', '\r', '\t'], "")
        .to_ascii_lowercase();
    s.split_once(':').is_none_or(|(scheme, _)| {
        scheme.len() == 1
            || scheme.contains(['/', '?', '#'])
            || matches!(
                scheme,
                "https" | "http" | "mailto" | "ftp" | "tel" | "ftps" | "file" | "sftp"
            )
    })
}
fn decorate(t: String, node: &V) -> String {
    let core = t.trim();
    if core.is_empty() {
        return t;
    }
    let mut s = core.to_owned();
    for (k, marker) in [("bold", "**"), ("italic", "*"), ("strikethrough", "~~")] {
        if node["formatting"][k] == true {
            s = format!("{marker}{s}{marker}")
        }
    }
    if let Some(href) = node["hyperlink"]
        .as_str()
        .filter(|v| !v.is_empty() && safe(v))
    {
        s = format!("[{s}]({})", destination(href))
    }
    format!(
        "{}{s}{}",
        &t[..t.len() - t.trim_start().len()],
        &t[t.trim_end().len()..]
    )
}
fn code(t: &str, lang: &str, inline: bool) -> String {
    if inline {
        let f = fence(t, 1);
        let pad = if t.starts_with('`')
            || t.ends_with('`')
            || t.starts_with(' ') && t.ends_with(' ') && !t.trim().is_empty()
        {
            " "
        } else {
            ""
        };
        format!("{f}{pad}{t}{pad}{f}")
    } else {
        let f = fence(t, 3);
        let lang = if lang == "unknown" {
            String::new()
        } else {
            lang.to_lowercase()
        };
        format!("{f}{lang}\n{t}\n{f}")
    }
}
/// Optional variants for retrieval. Both are off for the default Docling export.
#[derive(Debug, Clone, Copy, Default)]
pub struct MarkdownOptions {
    pub compact_tables: bool,
    pub page_markers: bool,
}
struct Writer<'a> {
    compact: bool,
    doc: &'a V,
    mode: ImageMode,
    plain: bool,
    anchors: bool,
    page: usize,
    seen: HashSet<&'a str>,
}
impl<'a> Writer<'a> {
    fn resolve(&self, r: &V) -> Option<&'a V> {
        self.doc.pointer(string(&r["$ref"]).strip_prefix('#')?)
    }
    fn labels(&self, pic: &V) -> Vec<Vec<&'a str>> {
        let mut labels = array(&pic["children"])
            .iter()
            .filter_map(|r| self.resolve(r))
            .filter(|v| v["label"] == "text" && v["content_layer"] != "furniture")
            .map(|v| string(&v["text"]));
        array(&pic["meta"]["docmill__label_rows"])
            .iter()
            .map(|n| labels.by_ref().take(index(n)).collect::<Vec<_>>())
            .filter(|r| !r.is_empty())
            .collect()
    }

    fn picture(&self, pic: &V) -> String {
        let uri = string(&pic["image"]["uri"]);
        let mut output=match self.mode {
            _ if self.plain=>String::new(),
            ImageMode::Embedded if uri.is_empty()=>"<!-- 🖼️❌ Image not available. Please use `PdfPipelineOptions(generate_picture_images=True)` -->".into(),
            ImageMode::Referenced if !uri.is_empty()&&!uri.starts_with("data:")=>format!("![Image]({})",image_path(uri)),
            ImageMode::Embedded if uri.starts_with("data:")=>format!("![Image]({uri})"),
            _=>"<!-- image -->".into()
        };
        for (i, row) in self.labels(pic).into_iter().enumerate() {
            if self.plain {
                if i > 0 {
                    output.push('\n')
                }
                output.push_str(&row.join(" · "));
            } else {
                output.push_str(if i == 0 { "\n\n> " } else { "  \n> " });
                output.push_str(&escape(&row.join(" · ")));
            }
        }
        output
    }
    fn grid(&mut self, data: &V, depth: usize) -> String {
        let (h, w) = (index(&data["num_rows"]), index(&data["num_cols"]));
        if w == 0 || h == 0 || h.saturating_mul(w) > 5_000_000 {
            return String::new();
        }
        let mut rows = vec![vec![String::new(); w]; h];
        let mut headers = vec![false; h];
        let mut body = vec![false; h];
        let mut flagged_below = false;
        let first = array(&data["table_cells"])
            .iter()
            .map(|c| index(&c["start_col_offset_idx"]))
            .min()
            .unwrap_or(0);
        for c in array(&data["table_cells"]) {
            let text = if let Some(group) = self.resolve(&c["ref"]) {
                self.node(group, depth + 1, false, 0)
            } else {
                string(&c["text"]).into()
            };
            let i = index(&c["start_row_offset_idx"]);
            let j = index(&c["start_col_offset_idx"]);
            let end = index(&c["end_col_offset_idx"]).min(w);
            if j >= end || i >= h {
                continue;
            }
            if c["column_header"] == true {
                headers[i] = true;
                flagged_below |= i > 0 && j == first
            } else if j != first && !string(&c["text"]).trim().is_empty() {
                body[i] = true
            }
            for row in rows
                .iter_mut()
                .take(index(&c["end_row_offset_idx"]))
                .skip(i)
            {
                row[j..end].fill(text.clone());
            }
        }
        let mut count = (0..h)
            .take_while(|&i| headers[i] && (!(flagged_below || i > 0) || !body[i]))
            .count();
        if count == 0 && !headers[1..].contains(&true) {
            count = 1
        }
        if count != 1 {
            let head = (0..w)
                .map(|j| {
                    let mut parts = rows[..count]
                        .iter()
                        .map(|r| r[j].as_str())
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>();
                    parts.dedup();
                    parts.join(" - ")
                })
                .collect();
            rows.splice(..count, [head]);
        }
        let padded = table(&rows);
        if !self.compact {
            return padded;
        }
        // MarkdownTableSerializer._compact_table. Every literal pipe in a
        // value has already been escaped and github separators have no colons.
        padded
            .lines()
            .enumerate()
            .map(|(i, line)| {
                let cells = line[1..line.len() - 1]
                    .split('|')
                    .map(|cell| if i == 1 { "-" } else { cell.trim() })
                    .collect::<Vec<_>>();
                format!("| {} |", cells.join(" | "))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn node(&mut self, n: &'a V, depth: usize, inline: bool, level: usize) -> String {
        if depth > 256
            || n["content_layer"] == "furniture"
            || !self.seen.insert(string(&n["self_ref"]))
        {
            return String::new();
        }
        let label = string(&n["label"]);
        let page = index(&n["prov"][0]["page_no"]);
        let mut parts = vec![];
        if self.anchors && page > 0 && page != self.page {
            self.page = page;
            parts.push(format!("<!-- page: {page} -->"))
        }
        if label != "code" {
            for cap in array(&n["captions"]) {
                if let Some(v) = self.resolve(cap) {
                    parts.push(self.node(v, depth + 1, true, level))
                }
            }
        }
        let mut children = array(&n["children"]);
        let mut text = string(&n["text"]);
        let heading = matches!(label, "section_header" | "title");
        let mut value = match label {
            "table" | "document_index" => {
                children = &[];
                self.grid(&n["data"], depth)
            }
            "picture" => {
                children = &[];
                self.picture(n)
            }
            "code" if !self.plain => decorate(
                code(
                    text,
                    string(&n["code_language"]),
                    inline || n["hyperlink"].is_string(),
                ),
                n,
            ),
            "formula" if text.is_empty() && !string(&n["orig"]).is_empty() => {
                "<!-- formula-not-decoded -->".to_owned()
            }
            "formula" if !self.plain && !text.is_empty() => {
                if inline {
                    format!("${text}$")
                } else {
                    format!("$${text}$$")
                }
            }
            _ if text.is_empty()
                && (heading || label == "list_item")
                && children
                    .first()
                    .and_then(|r| self.resolve(r))
                    .is_some_and(|v| v["label"] == "inline") =>
            {
                let group = self.resolve(&children[0]).unwrap();
                children = &children[1..];
                self.node(group, depth + 1, true, level)
            }
            _ if self.plain => text.to_owned(),
            _ => {
                let collapsed;
                if heading {
                    collapsed = text.replace('\n', " ");
                    text = &collapsed
                }
                let s = escape(text)
                    .split("\n\n")
                    .map(|s| s.replace('\n', "  \n"))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                decorate(s, n)
            }
        };
        if heading && !self.plain {
            let k = if label == "title" {
                1
            } else {
                index(&n["level"]).min(5) + 1
            };
            value = format!("{} {}", "#".repeat(k), value.replace("  \n", " "))
        }
        if label == "list_item" {
            let marker = string(&n["marker"]);
            let m = if matches!(marker, "-" | "+" | "*")
                || marker
                    .strip_suffix('.')
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            {
                marker.to_owned()
            } else if marker.chars().any(char::is_alphanumeric) {
                format!("- {marker}")
            } else {
                "-".into()
            };
            let pad = "    ".repeat(level);
            value = format!("{pad}{m} {}", value.replace('\n', &format!("\n{pad}")))
        }
        parts.push(value);
        let trailing = if label == "code" {
            array(&n["captions"])
        } else {
            &[]
        };
        for r in array(&n["footnotes"])
            .iter()
            .chain(trailing)
            .chain(children)
        {
            if let Some(child) = self.resolve(r) {
                let nested = usize::from(label == "list_item" && child["label"] == "list");
                parts.push(self.node(child, depth + 1, label == "inline", level + nested))
            }
        }
        parts.retain(|s| !s.is_empty());
        parts.join(match label {
            "inline" => "",
            "list" | "list_item" => "\n",
            _ => "\n\n",
        })
    }
}
impl DoclingDocument {
    fn render(&self, mode: ImageMode, plain: bool, options: MarkdownOptions) -> String {
        Writer {
            doc: &self.0,
            mode,
            plain,
            anchors: options.page_markers,
            compact: options.compact_tables,
            page: 0,
            seen: HashSet::new(),
        }
        .node(&self.0["body"], 0, false, 0)
    }
    pub fn markdown(&self, mode: ImageMode) -> String {
        self.export_markdown(mode, MarkdownOptions::default())
    }
    pub fn export_markdown(&self, mode: ImageMode, options: MarkdownOptions) -> String {
        self.render(mode, false, options)
    }
    pub fn anchored(&self, mode: ImageMode) -> String {
        self.export_markdown(
            mode,
            MarkdownOptions {
                page_markers: true,
                ..Default::default()
            },
        )
    }
    pub fn text(&self) -> String {
        self.render(ImageMode::Placeholder, true, MarkdownOptions::default())
    }
    pub fn json(&self) -> String {
        // The computed grid repeats merged cells. Rebuild only for JSON export.
        let mut copy = self.0.clone();
        if let Some(tables) = copy["tables"].as_array_mut() {
            for t in tables {
                let data = &mut t["data"];
                let (rows, cols) = (index(&data["num_rows"]), index(&data["num_cols"]));
                if rows == 0 || cols == 0 || rows.saturating_mul(cols) > 5_000_000 {
                    continue;
                }
                let mut grid = vec![vec![V::Null; cols]; rows];
                for c in array(&data["table_cells"]) {
                    for row in grid
                        .iter_mut()
                        .take(index(&c["end_row_offset_idx"]))
                        .skip(index(&c["start_row_offset_idx"]))
                    {
                        for v in row
                            .iter_mut()
                            .take(index(&c["end_col_offset_idx"]))
                            .skip(index(&c["start_col_offset_idx"]))
                        {
                            *v = c.clone()
                        }
                    }
                }
                data["grid"] = V::Array(grid.into_iter().map(V::Array).collect());
            }
        }
        serde_json::to_string_pretty(&copy).unwrap()
    }
}
