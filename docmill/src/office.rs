use super::*;
use anyhow::Result;
use roxmltree::{Document as Xml, Node};
use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
};
type Parts<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;
type Links = HashMap<String, String>;
fn bytes(z: &mut Parts, name: &str) -> Result<Vec<u8>> {
    let mut b = vec![];
    let part = z.by_name(name)?;
    let limit = 128 << 20;
    limits::check(
        Limit::ExpandedBytes,
        usize::try_from(part.size()).unwrap_or(usize::MAX),
        limit,
    )?;
    part.take((limit + 1) as u64).read_to_end(&mut b)?;
    limits::check(Limit::ExpandedBytes, b.len(), limit)?;
    Ok(b)
}
fn xml(z: &mut Parts, name: &str) -> Result<String> {
    Ok(String::from_utf8(bytes(z, name)?)?)
}
fn attr<'a>(n: Node<'a, '_>, key: &str) -> &'a str {
    n.attributes()
        .filter(|a| a.name() == key)
        .max_by_key(|a| a.namespace().is_some())
        .map_or("", |a| a.value())
}
fn find<'a, 'b>(n: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    n.descendants().find(|x| x.has_tag_name(tag))
}
fn prop<'a>(n: Node<'a, '_>, tag: &str, k: &str) -> &'a str {
    find(n, tag).map_or("", |x| attr(x, k))
}
fn val<'a>(n: Node<'a, '_>, tag: &str) -> &'a str {
    prop(n, tag, "val")
}
fn text(n: Node) -> String {
    n.descendants()
        .filter_map(|x| match x.tag_name().name() {
            "t" => x.text(),
            "br" => Some("\n"),
            "tab" => Some("\t"),
            _ => None,
        })
        .collect()
}
fn links(z: &mut Parts, path: &str) -> Links {
    relationships(z, path, None)
}
fn relationships(z: &mut Parts, path: &str, kind: Option<&str>) -> Links {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    let mut out = Links::new();
    if let Ok(s) = xml(z, &format!("{dir}/_rels/{file}.rels"))
        && let Ok(doc) = Xml::parse(&s)
    {
        for rel in doc.descendants().filter(|n| n.has_tag_name("Relationship")) {
            if let Some(kind) = kind
                && (attr(rel, "Type").rsplit('/').next() != Some(kind)
                    || attr(rel, "TargetMode") == "External")
            {
                continue;
            }
            let target = attr(rel, "Target");
            let dest = if attr(rel, "TargetMode") == "External" {
                target.to_string()
            } else {
                let mut pieces: Vec<_> = if target.starts_with('/') {
                    vec![]
                } else {
                    dir.split('/').collect()
                };
                for p in target.split('/') {
                    match p {
                        ".." => {
                            pieces.pop();
                        }
                        "" | "." => {}
                        _ => pieces.push(p),
                    }
                }
                pieces.join("/")
            };
            out.insert(attr(rel, "Id").into(), dest);
        }
    }
    out
}
fn pictures(d: &mut Document, z: &mut Parts, rels: &Links, p: &mut Page, n: Node) {
    for x in n
        .descendants()
        .filter(|x| matches!(x.tag_name().name(), "blip" | "imagedata"))
    {
        let id = attr(
            x,
            if x.has_tag_name("blip") {
                "embed"
            } else {
                "id"
            },
        );
        let b = rels
            .get(id)
            .and_then(|s| bytes(z, s).ok())
            .unwrap_or_default();
        p.blocks.push(d.picture(&b));
    }
}
fn rich(n: Node, rels: &Links) -> Vec<Run> {
    let mut s = Vec::new();
    for r in n.descendants().filter(|x| x.has_tag_name("r")) {
        let t = text(r);

        let on = |tag| {
            find(r, tag).is_some_and(|a| !matches!(attr(a, "val"), "0" | "false"))
                || attr(r, "b") == "1" && tag == "b"
                || prop(r, "rPr", tag) == "1"
        };
        let id = r
            .ancestors()
            .find(|a| a.has_tag_name("hyperlink"))
            .map_or(prop(r, "hlinkClick", "id"), |a| attr(a, "id"));
        if !t.is_empty() {
            s.push(Run {
                text: t,
                bold: on("b"),
                italic: on("i"),
                strike: on("strike"),
                link: rels.get(id).cloned(),
                code: false,
            })
        }
    }
    if s.is_empty() && !text(n).is_empty() {
        s.push(Run {
            text: text(n),
            ..Default::default()
        })
    }
    s
}
fn table(n: Node) -> Result<Block> {
    let mut expanded = 0usize;
    let mut grid: Vec<Vec<String>> = vec![];
    for tr in n.children().filter(|x| x.has_tag_name("tr")) {
        let mut row = vec![];
        for tc in tr.children().filter(|x| x.has_tag_name("tc")) {
            let mut t = tc
                .children()
                .filter(|x| x.has_tag_name("p"))
                .map(text)
                .collect::<Vec<_>>()
                .join(" ");
            if t.is_empty() {
                t = text(tc)
            }
            if find(tc, "vMerge").is_some()
                && val(tc, "vMerge") != "restart"
                && let Some(v) = grid.last().and_then(|r| r.get(row.len()))
            {
                t = v.clone()
            }
            let span = val(tc, "gridSpan")
                .parse::<usize>()
                .unwrap_or(1)
                .clamp(1, 256);
            expanded = expanded.saturating_add((t.len() + 32).saturating_mul(span));
            limits::check(Limit::ExpandedBytes, expanded, limits::TEXT_LIMIT)?;
            row.extend(std::iter::repeat_n(t, span));
        }
        grid.push(row)
    }
    Ok(Block::Table(grid))
}
fn word(d: &mut Document, z: &mut Parts) -> Result<()> {
    let file = "word/document.xml";
    let s = xml(z, file)?;
    let doc = Xml::parse(&s)?;
    let rels = links(z, file);
    let mut p = Page::default();
    let styles = xml(z, "word/styles.xml").unwrap_or_default();
    let styles = Xml::parse(&styles).ok();
    let numbering = xml(z, "word/numbering.xml").unwrap_or_default();
    let numbering = Xml::parse(&numbering).ok();
    let mut counters = HashMap::new();
    let body = find(doc.root(), "body").context("no Word body")?;
    for n in body.descendants().filter(|x| {
        matches!(x.tag_name().name(), "p" | "tbl")
            && !x
                .ancestors()
                .skip(1)
                .any(|a| matches!(a.tag_name().name(), "tbl" | "p"))
    }) {
        if n.has_tag_name("tbl") {
            p.blocks.push(table(n)?);
            pictures(d, z, &rels, &mut p, n);
            continue;
        }
        let id = val(n, "pStyle");
        let style = styles.as_ref().and_then(|s| {
            s.descendants()
                .find(|x| x.has_tag_name("style") && attr(*x, "styleId") == id)
        });
        let name = style
            .map_or(id, |x| val(x, "name"))
            .to_lowercase()
            .replace(' ', "");
        let runs = rich(n, &rels);
        let t: String = runs.iter().map(|r| r.text.as_str()).collect();
        if !t.is_empty() {
            let num = find(n, "numPr").or_else(|| style.and_then(|x| find(x, "numPr")));
            let level = name
                .strip_prefix("heading")
                .and_then(|x| x.parse::<usize>().ok())
                .or_else(|| {
                    val(n, "outlineLvl")
                        .parse::<usize>()
                        .ok()
                        .map(|x| x.min(5) + 1)
                });
            p.blocks.push(if name == "title" {
                Block::Heading(1, t)
            } else if let Some(l) = level {
                Block::Heading(l.min(5) + 1, t)
            } else if name == "caption" {
                Block::Caption(t)
            } else if num.is_some_and(|x| val(x, "numId") != "0")
                || name.starts_with("listbullet")
                || name.starts_with("listnumber")
            {
                let num = num.unwrap_or(n);
                let id = val(num, "numId");
                let depth = val(num, "ilvl").parse().unwrap_or(0);
                let ordered = numbering
                    .as_ref()
                    .and_then(|doc| {
                        let a = doc
                            .descendants()
                            .find(|x| x.has_tag_name("num") && attr(*x, "numId") == id)?;
                        let b = doc.descendants().find(|x| {
                            x.has_tag_name("abstractNum")
                                && attr(*x, "abstractNumId") == val(a, "abstractNumId")
                        })?;
                        b.children()
                            .find(|x| {
                                x.has_tag_name("lvl") && attr(*x, "ilvl") == depth.to_string()
                            })
                            .map(|x| val(x, "numFmt") != "bullet")
                    })
                    .unwrap_or(name.starts_with("listnumber"));
                let marker = if ordered {
                    let i = counters.entry((id, depth)).or_insert(0);
                    *i += 1;
                    format!("{i}.")
                } else {
                    "-".into()
                };
                Block::RichList(depth, marker, runs)
            } else {
                Block::Inline(runs)
            })
        }
        pictures(d, z, &rels, &mut p, n)
    }
    d.pages.push(p);
    Ok(())
}
fn shape_bounds(n: Node) -> Option<[f32; 4]> {
    let transform = find(n, "xfrm")?;
    let x: f32 = prop(transform, "off", "x").parse().ok()?;
    let y: f32 = prop(transform, "off", "y").parse().ok()?;
    Some([
        x,
        y,
        x + prop(transform, "ext", "cx").parse::<f32>().ok()?,
        y + prop(transform, "ext", "cy").parse::<f32>().ok()?,
    ])
}
// Placeholders inherit transforms from the slide layout, then the master.
fn placeholders(z: &mut Parts, rels: &Links) -> BTreeMap<String, [f32; 4]> {
    let mut result = BTreeMap::new();
    let mut links_for_part = rels.clone();
    for folder in ["slideLayouts", "slideMasters"] {
        let Some(path) = links_for_part
            .values()
            .filter(|s| s.split('/').any(|p| p == folder))
            .min()
        else {
            break;
        };
        if let Ok(s) = xml(z, path)
            && let Ok(doc) = Xml::parse(&s)
        {
            for n in doc.descendants().filter(|n| n.has_tag_name("sp")) {
                if let Some(ph) = find(n, "ph")
                    && let Some(rect) = shape_bounds(n)
                {
                    result.entry(attr(ph, "idx").to_owned()).or_insert(rect);
                }
            }
        }
        links_for_part = links(z, path);
    }
    result
}
fn slide(d: &mut Document, z: &mut Parts, rels: &Links, p: &mut Page, root: Node) -> Result<()> {
    let inherited = placeholders(z, rels);
    for n in root
        .descendants()
        .filter(|x| matches!(x.tag_name().name(), "sp" | "pic" | "tbl"))
    {
        let bounds = shape_bounds(n)
            .or_else(|| find(n, "ph").and_then(|ph| inherited.get(attr(ph, "idx")).copied()))
            .unwrap_or([0., 0., p.width, p.height]);
        match n.tag_name().name() {
            "pic" => pictures(d, z, rels, p, n),
            "tbl" => p.blocks.push(table(n)?),
            _ => {
                let ph = find(n, "ph");
                let kind = prop(n, "ph", "type");
                let mut i = 0;
                for para in n.descendants().filter(|x| x.has_tag_name("p")) {
                    let runs = rich(para, rels);
                    let t: String = runs.iter().map(|r| r.text.as_str()).collect();
                    let depth = prop(para, "pPr", "lvl").parse().unwrap_or(0);
                    let ordered = find(para, "buAutoNum").is_some();
                    if matches!(kind, "title" | "ctrTitle") {
                        if !t.is_empty() {
                            p.blocks.push(Block::Heading(1, t))
                        }
                    } else if find(para, "buNone").is_none()
                        && (ordered
                            || find(para, "buChar").is_some()
                            || ph.is_some() && matches!(kind, "" | "body" | "obj"))
                    {
                        i += 1;
                        p.blocks.push(Block::RichList(
                            depth,
                            if ordered { format!("{i}.") } else { "-".into() },
                            runs,
                        ))
                    } else if !t.is_empty() {
                        p.blocks.push(Block::Inline(runs))
                    }
                }
            }
        }
        p.bounds.resize(p.blocks.len(), bounds);
    }
    Ok(())
}
/// Follow the slide relationship, since slide and note part numbers
/// need not agree. Ignore dates, headers, footers and slide thumbnails.
fn speaker_notes(z: &mut Parts, path: &str, p: &mut Page) -> Result<()> {
    let notes = relationships(z, path, Some("notesSlide"));
    let Some(name) = notes.values().min() else {
        return Ok(());
    };
    let xml = xml(z, name)?;
    let doc = Xml::parse(&xml)?;
    let mut first = true;
    for sp in doc.descendants().filter(|n| n.has_tag_name("sp")) {
        if find(sp, "ph").is_some() && prop(sp, "ph", "type") != "body" {
            continue;
        }
        for para in sp.descendants().filter(|n| n.has_tag_name("p")) {
            let line = text(para);
            if line.trim().is_empty() {
                continue;
            }
            if first {
                p.blocks.push(Block::Heading(2, "Speaker notes".into()));
                first = false;
            }
            p.blocks.push(Block::Text(line.trim().into()));
        }
    }
    Ok(())
}
fn coord(s: &str) -> Option<(usize, usize)> {
    let mut col = 0usize;
    for c in s.bytes().take_while(u8::is_ascii_alphabetic) {
        col = col
            .checked_mul(26)?
            .checked_add((c.to_ascii_uppercase() - 64) as usize)?
    }
    let row = s.trim_start_matches(char::is_alphabetic).parse().ok()?;
    ((1..=1048576).contains(&row) && (1..=16384).contains(&col)).then_some((row, col))
}
fn sheet(p: &mut Page, root: Node, shared: &[String]) -> Result<()> {
    let mut cells = BTreeMap::new();
    let mut expanded = 0usize;
    for c in root.descendants().filter(|x| x.has_tag_name("c")) {
        let Some(pos) = coord(attr(c, "r")) else {
            continue;
        };
        let v = find(c, "v").and_then(|v| v.text()).unwrap_or("");
        let t = match attr(c, "t") {
            "s" => shared
                .get(v.parse::<usize>()?)
                .context("shared string index")?
                .clone(),
            "inlineStr" => text(c),
            "b" => if v == "1" { "True" } else { "False" }.into(),
            // Excel General uses 15 significant digits. Keep integer identifiers intact.
            "" | "n"
                if v.contains('.')
                    && v.len() > 16
                    && v.parse::<f64>().is_ok_and(f64::is_finite) =>
            {
                let value = v.parse::<f64>()?;
                format!("{value:.14e}").parse::<f64>()?.to_string()
            }
            _ => v.to_string(),
        };
        if !t.is_empty() {
            expanded = expanded.saturating_add(t.len() + 64);
            limits::check(Limit::ExpandedBytes, expanded, limits::TEXT_LIMIT)?;
            cells.insert(pos, t);
        }
    }
    for &(row, col) in cells.keys() {
        p.width = p.width.max(col as f32);
        p.height = p.height.max(row as f32)
    }
    let mut horizontal = BTreeMap::new();
    for r in root.descendants().filter(|x| x.has_tag_name("mergeCell")) {
        if let Some((start, end)) = attr(r, "ref").split_once(':')
            && let (Some(a), Some(b)) = (coord(start), coord(end))
            && let Some(t) = cells.get(&a).cloned()
        {
            anyhow::ensure!(
                b.0.saturating_sub(a.0) < 10000
                    && b.1.saturating_sub(a.1) < 1024
                    && (b.0.saturating_sub(a.0) + 1) * (b.1.saturating_sub(a.1) + 1)
                        < 64_000_000 / (t.len() + 64),
                "merge too large"
            );
            expanded = expanded.saturating_add(
                (b.0.saturating_sub(a.0) + 1) * (b.1.saturating_sub(a.1) + 1) * (t.len() + 64),
            );
            limits::check(Limit::ExpandedBytes, expanded, limits::TEXT_LIMIT)?;
            if a.0 == b.0 && a.1 < b.1 {
                horizontal.insert(a, b.1);
            }
            for i in a.0..=b.0 {
                for j in a.1..=b.1 {
                    cells.insert((i, j), t.clone());
                }
            }
        }
    }
    // Split at empty rows, then at entirely empty columns.
    let mut rows = vec![];
    let mut prev = 0;
    for &(r, _) in cells.keys() {
        if prev != r {
            if r > prev + 1 || rows.is_empty() {
                rows.push(vec![])
            }
            rows.last_mut().unwrap().push(r);
            prev = r
        }
    }
    for group in rows {
        let mut cols: Vec<_> = cells
            .range((group[0], 0)..=(*group.last().unwrap(), usize::MAX))
            .map(|((_, c), _)| *c)
            .collect();
        cols.sort_unstable();
        cols.dedup();
        limits::check(
            Limit::TableCells,
            cols.len().saturating_mul(group.len()),
            limits::CELL_LIMIT,
        )?;
        for span in cols.chunk_by(|a, b| *b == *a + 1) {
            // A full-width merge above distinct columns is a single
            // worksheet title. A partial merge still belongs to the grid.
            let mut rows = group.as_slice();
            if let [title, next, ..] = rows
                && horizontal
                    .get(&(*title, span[0]))
                    .is_some_and(|end| Some(end) == span.last())
                && span
                    .iter()
                    .filter_map(|col| cells.get(&(*next, *col)))
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    >= 2
                && let Some(value) = cells.get(&(*title, span[0]))
            {
                p.blocks.push(Block::Text(value.clone()));
                rows = &rows[1..];
            }
            p.blocks.push(Block::Table(
                rows.iter()
                    .map(|r| {
                        span.iter()
                            .map(|c| cells.remove(&(*r, *c)).unwrap_or_default())
                            .collect()
                    })
                    .collect(),
            ))
        }
    }
    Ok(())
}
pub fn read(d: &mut Document, data: &[u8], kind: &str, options: &Options) -> Result<()> {
    let mut z = zip::ZipArchive::new(Cursor::new(data))?;
    if kind == "docx" {
        return word(d, &mut z);
    }
    let slides = kind == "pptx";
    let (file, tag) = if slides {
        ("ppt/presentation.xml", "sldId")
    } else {
        ("xl/workbook.xml", "sheet")
    };
    let main = xml(&mut z, file)?;
    let doc = Xml::parse(&main)?;
    let parts = doc.descendants().filter(|x| x.has_tag_name(tag));
    let total = parts.clone().count();
    options.check(Limit::Pages, total as u64)?;
    let links_main = links(&mut z, file);
    let mut shared = vec![];
    if !slides && let Ok(s) = xml(&mut z, "xl/sharedStrings.xml") {
        shared = Xml::parse(&s)?
            .descendants()
            .filter(|n| n.has_tag_name("si"))
            .map(text)
            .collect()
    }
    for n in parts {
        options.check_cancelled()?;
        let path = links_main
            .get(attr(n, "id"))
            .context("missing part relationship")?;
        let s = xml(&mut z, path)?;
        let part = Xml::parse(&s)?;
        let rels = links(&mut z, path);
        let mut p = Page {
            number: Some(d.pages.len() + 1),
            name: attr(n, "name").into(),
            ..Default::default()
        };
        if slides {
            p.width = prop(doc.root(), "sldSz", "cx").parse().unwrap_or(0.);
            p.height = prop(doc.root(), "sldSz", "cy").parse().unwrap_or(0.);
            slide(d, &mut z, &rels, &mut p, part.root())?;
            if options.speaker_notes {
                speaker_notes(&mut z, path, &mut p)?;
            }
        } else {
            sheet(&mut p, part.root(), &shared)?;
            for drawing in part.descendants().filter(|x| x.has_tag_name("drawing")) {
                if let Some(path) = rels.get(attr(drawing, "id")) {
                    let s = xml(&mut z, path)?;
                    let r = links(&mut z, path);
                    pictures(d, &mut z, &r, &mut p, Xml::parse(&s)?.root())
                }
            }
        }
        d.pages.push(p);
        options.completed(d.pages.len(), total)?;
    }
    Ok(())
}
