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
/// Python's `textwrap.indent`: prefix every line that is not only whitespace.
fn indent(text: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if line
            .chars()
            .any(|c| !(c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)))
        {
            out.push_str(prefix)
        }
        out.push_str(line)
    }
    out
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
// A nonempty fragment owns its leading separator. Emit it only when a
// descendant actually writes text. Inline groups and table cells are
// rendered off to the side, then recorded once at their final position.
#[derive(Default)]
struct Render {
    text: String,
    index: Option<AgentIndex>,
    newlines: usize,
    anchors: bool,
    last_page: usize,
}

impl Render {
    fn append(&mut self, sep: &str, value: &str) -> LineRange {
        self.text.push_str(sep);
        self.text.push_str(value);
        let mut range = LineRange {
            first_line: 0,
            last_line: 0,
        };
        if self.index.is_some() {
            self.newlines += sep.matches('\n').count();
            range.first_line = self.newlines + 1;
            self.newlines += value.matches('\n').count();
            range.last_line = self.newlines + usize::from(!value.ends_with('\n'));
        }
        range
    }
    fn emit(&mut self, mut sep: &str, value: &str, page: usize) -> (usize, LineRange) {
        if self.anchors && page > 0 && self.last_page != page {
            let range = self.append(sep, &format!("<!-- page: {page} -->"));
            if let Some(idx) = &mut self.index {
                idx.include(page, range)
            }
            sep = "\n\n";
        }
        if page > 0 {
            self.last_page = page;
        }
        let page = self.last_page.max(1);
        let range = self.append(sep, value);
        if let Some(idx) = &mut self.index {
            idx.include(page, range)
        }
        (page, range)
    }
}

#[derive(Default, Clone, Copy)]
struct Scope {
    depth: usize,
    level: usize,
    inline: bool,
    page: usize,
    /// A caption or footnote printed by its table, picture or code item: docling-core
    /// prints its escaped text only (no formatting, hyperlink or hard line breaks).
    caption: bool,
}
struct Writer<'a> {
    compact: bool,
    doc: &'a V,
    mode: ImageMode,
    plain: bool,
    office: bool,
    part_number: usize,
    seen: HashSet<&'a str>,
    /// Captions and footnotes of any item reachable from the body (docling-core
    /// `_captions_of_some_item`, `_footnotes_of_some_item`): printed only by their item.
    attached: HashSet<&'a str>,
    /// The last list item had blocks after its text: docling-core leaves a blank
    /// line before the next item.
    gap: bool,
    /// Rendering a rich table cell: a table met inside is flattened
    /// (docling-core `_nested_in_table`).
    in_cell: usize,
}
impl<'a> Writer<'a> {
    /// docling-core `_collect_subtree_text`: every text in the subtree joined with
    /// spaces (an inline group's runs as they are); a table gives its grid cells'
    /// text, a cell repeated in each slot it spans, rich cells once.
    fn flat(&self, n: &'a V, depth: usize) -> String {
        if depth > 256
            || matches!(
                n["content_layer"].as_str(),
                Some("furniture" | "notes" | "invisible")
            )
        {
            return String::new();
        }
        let mut parts: Vec<String> = Vec::new();
        if n["label"] == "table" {
            let data = &n["data"];
            let (h, w) = (index(&data["num_rows"]), index(&data["num_cols"]));
            if h.saturating_mul(w) > 5_000_000 {
                return String::new();
            }
            let mut grid: Vec<Option<&V>> = vec![None; h * w];
            for c in array(&data["table_cells"]) {
                for i in index(&c["start_row_offset_idx"])..index(&c["end_row_offset_idx"]).min(h) {
                    for j in
                        index(&c["start_col_offset_idx"])..index(&c["end_col_offset_idx"]).min(w)
                    {
                        grid[i * w + j] = Some(c)
                    }
                }
            }
            let mut rich = HashSet::new();
            for c in grid.into_iter().flatten() {
                let text = match self.resolve(&c["ref"]) {
                    Some(group) => {
                        let origin = (
                            index(&c["start_row_offset_idx"]),
                            index(&c["start_col_offset_idx"]),
                        );
                        if !rich.insert(origin) {
                            continue;
                        }
                        self.flat(group, depth + 1)
                    }
                    None => string(&c["text"]).to_owned(),
                };
                if !text.is_empty() {
                    parts.push(text)
                }
            }
            return parts.join(" ");
        }
        let text = string(&n["text"]);
        if string(&n["self_ref"]).starts_with("#/texts/") && !text.is_empty() {
            parts.push(text.to_owned())
        }
        for r in array(&n["children"]) {
            if let Some(child) = self.resolve(r) {
                let t = self.flat(child, depth + 1);
                if !t.is_empty() {
                    parts.push(t)
                }
            }
        }
        parts.join(if n["label"] == "inline" { "" } else { " " })
    }
    fn mark_seen(&mut self, n: &'a V, depth: usize) {
        self.seen.insert(string(&n["self_ref"]));
        for r in array(&n["children"]) {
            if let Some(child) = self.resolve(r).filter(|_| depth < 256) {
                self.mark_seen(child, depth + 1)
            }
        }
    }
    fn resolve(&self, r: &V) -> Option<&'a V> {
        self.doc.pointer(string(&r["$ref"]).strip_prefix('#')?)
    }
    /// 1-based position of `item` among the children of `list` when the list's first
    /// child is an enumerated list item (docling-core `first_item_is_enumerated`).
    fn position_number(&self, list: Option<&'a V>, item: &V) -> Option<usize> {
        let list = list.filter(|l| matches!(string(&l["label"]), "list" | "ordered_list"))?;
        let kids = array(&list["children"]);
        let first = self.resolve(kids.first()?)?;
        if first["label"] != "list_item" || first["enumerated"] != true {
            return None;
        }
        // docling-core starts from -1, so an item it cannot find is numbered 0.
        Some(
            kids.iter()
                .position(|r| r["$ref"] == item["self_ref"])
                .map_or(0, |p| p + 1),
        )
    }
    fn labels(&self, pic: &V) -> Vec<Vec<&'a str>> {
        let mut labels = array(&pic["children"])
            .iter()
            .filter_map(|r| self.resolve(r))
            .filter(|v| {
                v["label"] == "text"
                    && !matches!(
                        v["content_layer"].as_str(),
                        Some("furniture" | "notes" | "invisible")
                    )
            })
            .map(|v| string(&v["text"]));
        array(&pic["meta"]["docmill__label_rows"])
            .iter()
            .map(|n| labels.by_ref().take(index(n)).collect::<Vec<_>>())
            .filter(|r| !r.is_empty())
            .collect()
    }

    fn associations(&self, pic: &V, count: usize) -> Vec<Association> {
        array(&pic["meta"]["docmill__associations"])
            .iter()
            .filter_map(|v| serde_json::from_value::<Association>(v.clone()).ok())
            .filter(|a| !a.labels.is_empty() && a.labels.iter().all(|&i| i < count))
            .collect()
    }

    // Keep the original row count and the reading order in the index.
    // Space each adjacent pair as one unit. Explicitly name the target
    // of an arrow when the two ends lie on different baselines.
    fn grouped(&self, pic: &V) -> Vec<String> {
        let rows = self.labels(pic);
        let flat = rows.iter().flatten().copied().collect::<Vec<_>>();
        let links = self.associations(pic, flat.len());
        let mut adjacent = vec![false; flat.len()];
        let mut suffix = vec![String::new(); flat.len()];
        for a in &links {
            match (a.kind.as_str(), a.labels.as_slice()) {
                ("component" | "pin" | "axis", [l, r]) if *r == l + 1 => adjacent[*r] = true,
                ("signal", [sig, target]) => suffix[*sig] = format!(" → {}", flat[*target]),
                ("series", [key, curve]) => suffix[*key] = format!(" ↔ {}", flat[*curve]),
                ("timing", [param, from, to]) => {
                    suffix[*param] = format!(" ({} → {})", flat[*from], flat[*to])
                }
                _ => {}
            }
        }
        let mut i = 0;
        rows.into_iter()
            .map(|row| {
                let mut out = String::new();
                for t in row {
                    if !out.is_empty() {
                        out.push_str(if adjacent[i] { " " } else { " · " })
                    }
                    out.push_str(t);
                    out.push_str(&suffix[i]);
                    i += 1;
                }
                out
            })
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
        for (i, row) in self.grouped(pic).into_iter().enumerate() {
            if self.plain {
                if i > 0 {
                    output.push('\n')
                }
                output.push_str(&row);
            } else {
                output.push_str(if i == 0 { "\n\n> " } else { "  \n> " });
                output.push_str(&escape(&row));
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
                self.in_cell += 1;
                let text = self.detached(group, depth + 1, false, 0);
                self.in_cell -= 1;
                text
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
    fn detached(&mut self, n: &'a V, depth: usize, inline: bool, level: usize) -> String {
        let mut render = Render::default();
        self.node(
            n,
            Scope {
                depth,
                level,
                inline,
                page: 0,
                caption: false,
            },
            "",
            &mut render,
        );
        render.text
    }
    fn record(&self, idx: &mut AgentIndex, n: &V, value: &str, page: usize, range: LineRange) {
        let LineRange {
            first_line,
            last_line,
        } = range;
        let caption = || {
            let parts: Vec<_> = array(&n["captions"])
                .iter()
                .filter_map(|r| self.resolve(r))
                .filter_map(|v| v["text"].as_str())
                .filter(|s| !s.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join(" "))
        };
        let id = || string(&n["self_ref"]).to_string();
        match string(&n["label"]) {
            "section_header" | "title" => {
                if let Some((prefix, text)) = value.split_once(' ') {
                    idx.headings.push(IndexHeading {
                        level: prefix.len(),
                        text: text.into(),
                        line: first_line,
                        page,
                    });
                }
            }
            "table" | "document_index" => {
                let mut pages = vec![page];
                for prov in array(&n["prov"]) {
                    let p = index(&prov["page_no"]);
                    if p > 0 && !pages.contains(&p) {
                        idx.include(p, range);
                        pages.push(p);
                    }
                }
                let header = value
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim_matches('|')
                    .split('|')
                    .map(|s| s.trim().to_owned())
                    .collect();
                idx.tables.push(IndexTable {
                    id: id(),
                    caption: caption(),
                    pages,
                    first_line,
                    last_line,
                    header,
                    row_count: last_line.saturating_sub(first_line + 1),
                });
            }
            "picture" => {
                let labels: Vec<String> = self
                    .labels(n)
                    .into_iter()
                    .flatten()
                    .map(String::from)
                    .collect();
                idx.figures.push(IndexFigure {
                    id: id(),
                    caption: caption(),
                    page,
                    first_line,
                    last_line,
                    associations: self.associations(n, labels.len()),
                    labels,
                });
            }
            _ => {}
        }
    }
    fn node(&mut self, n: &'a V, scope: Scope, before: &str, out: &mut Render) {
        let Scope {
            depth,
            level,
            inline,
            caption: floating,
            ..
        } = scope;
        let me = string(&n["self_ref"]);
        if depth > 256
            || matches!(
                n["content_layer"].as_str(),
                Some("furniture" | "notes" | "invisible")
            )
            || !floating && me.starts_with("#/texts/") && self.attached.contains(me)
            || !self.seen.insert(me)
        {
            return;
        }
        let label = string(&n["label"]);
        let mut page = index(&n["prov"][0]["page_no"]);
        if page == 0 {
            page = scope.page;
            // Office rich text can be in groups with no provenance at all.
            // Each top-level slide or sheet still owns a logical page.
            if depth == 1 && matches!(label, "chapter" | "sheet") && self.office {
                self.part_number += 1;
                page = self.part_number;
            }
        }
        let owner = if matches!(label, "table" | "picture" | "caption" | "list_item") {
            let parent = self.resolve(&n["parent"]);
            if label == "caption"
                && parent.is_some_and(|p| matches!(string(&p["label"]), "table" | "picture"))
            {
                parent.and_then(|p| self.resolve(&p["parent"]))
            } else {
                parent
            }
        } else {
            None
        };
        let start = out.text.len();
        let sep = |out: &Render| {
            if out.text.len() == start {
                before
            } else {
                match label {
                    "inline" => "",
                    "list" | "list_item" => "\n",
                    _ => "\n\n",
                }
            }
        };
        if self.in_cell > 0 && label == "table" {
            let text = self.flat(n, depth);
            self.mark_seen(n, depth);
            if !text.is_empty() {
                let (actual, range) = out.emit(before, &text, page);
                if let Some(idx) = &mut out.index {
                    self.record(idx, n, &text, actual, range)
                }
            }
            return;
        }
        let inner = Scope {
            depth: depth + 1,
            level,
            inline: true,
            page,
            caption: false,
        };
        if label != "code" {
            for cap in array(&n["captions"]) {
                if let Some(v) = self.resolve(cap) {
                    let scope = Scope {
                        caption: true,
                        ..inner
                    };
                    self.node(v, scope, sep(out), out)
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
            "code" if !self.plain && floating => code(
                text,
                string(&n["code_language"]),
                inline || n["hyperlink"].is_string(),
            ),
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
                self.detached(group, depth + 1, true, level)
            }
            _ if self.plain => text.to_owned(),
            _ if floating => escape(text),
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
        let consumed = children.len() < array(&n["children"]).len();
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
            } else if marker.is_empty() {
                // docling-core: an item without its own marker in a list whose first
                // item is enumerated takes its 1-based position among the list's children.
                self.position_number(owner, n)
                    .map_or_else(|| "-".into(), |k| format!("{k}."))
            } else {
                "-".into()
            };
            let pad = "    ".repeat(level);
            // docling-core `_serialize_list_continuations`: unless every child is a
            // list, all children are blocks written after the text, indented to the
            // content column (the first marker's width plus one).
            let blocks = children.iter().filter_map(|r| self.resolve(r)).any(|c| {
                !matches!(string(&c["label"]), "list" | "ordered_list")
                    && !self.seen.contains(string(&c["self_ref"]))
            });
            if blocks {
                let column = " ".repeat(m.split(' ').next().unwrap_or("").len() + 1);
                let kids: Vec<&V> = children.iter().filter_map(|r| self.resolve(r)).collect();
                let parts: Vec<String> = kids
                    .into_iter()
                    .map(|c| self.detached(c, depth + 1, false, 0))
                    .filter(|t| !t.is_empty())
                    .map(|t| indent(&t, &column))
                    .collect();
                let first_sep = if string(&n["text"]).is_empty() && !consumed {
                    "\n"
                } else {
                    "\n\n"
                };
                let item = indent(
                    &format!("{m} {value}{first_sep}{}", parts.join("\n\n")),
                    &pad,
                );
                let (actual, range) = out.emit(sep(out), &item, page);
                if let Some(idx) = &mut out.index {
                    self.record(idx, n, &item, actual, range)
                }
                self.gap = true;
                return;
            }
            let empty_parent = owner.is_some_and(|p| {
                p["children"][0]["$ref"] == n["self_ref"]
                    && self
                        .resolve(&p["parent"])
                        .is_some_and(|g| g["label"] == "list")
            });
            let first = if empty_parent && level > 0 {
                format!("{}-   ", "    ".repeat(level - 1))
            } else {
                pad.clone()
            };
            value = format!("{first}{m} {}", value.replace('\n', &format!("\n{pad}")))
        } else if !value.is_empty() && owner.is_some_and(|p| p["label"] == "list") {
            let pad = " ".repeat(level * 4);
            value = format!("{pad}{}", value.replace('\n', &format!("\n{pad}")))
        }
        if !value.is_empty() {
            let (actual, range) = out.emit(sep(out), &value, page);
            if let Some(idx) = &mut out.index {
                self.record(idx, n, &value, actual, range)
            }
        }
        let trailing = if label == "code" {
            array(&n["captions"])
        } else {
            &[]
        };
        let attached = array(&n["footnotes"]).len() + trailing.len();
        let list = matches!(label, "list" | "ordered_list");
        for (i, r) in array(&n["footnotes"])
            .iter()
            .chain(trailing)
            .chain(children)
            .enumerate()
        {
            if let Some(child) = self.resolve(r) {
                let nested =
                    usize::from(matches!(label, "list" | "list_item") && child["label"] == "list");
                let gap = std::mem::take(&mut self.gap) && list && out.text.len() != start;
                let before = if gap { "\n\n" } else { sep(out) };
                self.node(
                    child,
                    Scope {
                        inline: label == "inline",
                        level: level + nested,
                        caption: i < attached,
                        ..inner
                    },
                    before,
                    out,
                )
            }
        }
        if list {
            self.gap = false
        }
    }
}
impl DoclingDocument {
    fn render(
        &self,
        mode: ImageMode,
        plain: bool,
        options: MarkdownOptions,
        source: Option<IndexSource>,
    ) -> Render {
        let mut out = Render {
            anchors: options.page_markers,
            index: source.map(|source| {
                let pages = self.0["pages"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.keys())
                    .filter_map(|s| s.parse::<usize>().ok())
                    .filter(|&n| n > 0);
                AgentIndex::new(source, pages)
            }),
            ..Default::default()
        };
        let mime = string(&self.0["origin"]["mimetype"]);
        let mut attached = HashSet::new();
        collect_attached(&self.0, &self.0["body"], 0, &mut attached);
        Writer {
            doc: &self.0,
            attached,
            gap: false,
            in_cell: 0,
            mode,
            plain,
            compact: options.compact_tables,
            seen: HashSet::new(),
            office: mime.contains("presentationml") || mime.contains("spreadsheetml"),
            part_number: 0,
        }
        .node(&self.0["body"], Scope::default(), "", &mut out);
        if let Some(index) = &mut out.index {
            index.finish(&out.text)
        }
        out
    }
    /// Render Markdown and collect line positions during the same traversal.
    pub fn export_indexed(
        &self,
        mode: ImageMode,
        options: MarkdownOptions,
        source: IndexSource,
    ) -> (String, AgentIndex) {
        let out = self.render(mode, false, options, Some(source));
        (out.text, out.index.expect("index source supplied"))
    }
    pub fn markdown(&self, mode: ImageMode) -> String {
        self.export_markdown(mode, MarkdownOptions::default())
    }
    pub fn export_markdown(&self, mode: ImageMode, options: MarkdownOptions) -> String {
        self.render(mode, false, options, None).text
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
        self.render(
            ImageMode::Placeholder,
            true,
            MarkdownOptions::default(),
            None,
        )
        .text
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

/// Captions and footnotes of every item reachable from the body, pictures'
/// children included, in all layers.
fn collect_attached<'a>(doc: &'a V, n: &'a V, depth: usize, out: &mut HashSet<&'a str>) {
    if depth > 256 {
        return;
    }
    for key in ["captions", "footnotes"] {
        out.extend(array(&n[key]).iter().filter_map(|r| r["$ref"].as_str()));
    }
    for r in array(&n["children"]) {
        if let Some(child) = string(&r["$ref"])
            .strip_prefix('#')
            .and_then(|p| doc.pointer(p))
        {
            collect_attached(doc, child, depth + 1, out)
        }
    }
}
