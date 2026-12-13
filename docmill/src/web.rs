use super::*;
use anyhow::Result;
use base64::Engine;
use scraper::{ElementRef as El, Html, Selector};
fn hidden(e: El) -> bool {
    matches!(
        e.value().name(),
        "script" | "style" | "template" | "noscript" | "head" | "svg" | "nav" | "footer"
    ) || e.attr("hidden").is_some()
        || e.attr("aria-hidden") == Some("true")
        || e.attr("style")
            .is_some_and(|s| s.replace(' ', "").contains("display:none"))
}
fn select(s: &str) -> Selector {
    Selector::parse(s).unwrap()
}
fn raw(e: El) -> String {
    e.text().collect::<String>().replace('\u{a0}', " ")
}
// Normalize each text node before coalescing adjacent runs with identical style.
// A line break at a style boundary is whitespace, one within a run is hard.
fn append(runs: &mut Vec<Run>, style: &Run, t: &str) {
    if t.is_empty() {
        return;
    }
    if let Some(r) = runs.last_mut()
        && r.bold == style.bold
        && r.italic == style.italic
        && r.strike == style.strike
        && r.code == style.code
        && r.link == style.link
    {
        r.text += t
    } else {
        runs.push(Run {
            text: t.into(),
            ..style.clone()
        })
    }
}
fn node_text(runs: &mut Vec<Run>, style: &Run, t: &str) {
    if t.trim().is_empty() && t.contains('\n') {
        return;
    }
    let mut out = String::new();
    for c in t.chars() {
        if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ')
            }
        } else {
            out.push(if matches!(c, '—' | '–') { '-' } else { c })
        }
    }
    append(runs, style, &out)
}
fn collect(e: El, mut style: Run, runs: &mut Vec<Run>) {
    match e.value().name() {
        "br" => {
            append(runs, &style, "\n");
            return;
        }
        "code" | "kbd" | "samp" => style.code = true,
        "strong" | "b" => style.bold = true,
        "em" | "i" | "var" => style.italic = true,
        "del" | "s" => style.strike = true,
        "a" => style.link = e.attr("href").map(String::from),
        "ul" | "ol" | "dl" | "table" | "figure" | "img" | "pre" => return,
        _ => {}
    }
    for c in e.children() {
        if e.value().name() == "dd"
            && c.value().as_text().is_some_and(|t| t.trim().is_empty())
            && c.prev_sibling()
                .and_then(El::wrap)
                .is_some_and(|a| a.value().name() == "p")
            && c.next_sibling()
                .and_then(El::wrap)
                .is_some_and(|a| a.value().name() == "p")
        {
            append(runs, &style, " ")
        }
        if let Some(t) = c.value().as_text() {
            node_text(runs, &style, t)
        } else if let Some(a) = El::wrap(c)
            && !hidden(a)
        {
            collect(a, style.clone(), runs)
        }
    }
}
fn normalized(runs: Vec<Run>) -> Vec<Run> {
    let mut result: Vec<Run> = vec![];
    let mut space = false;
    for mut r in runs {
        if r.text.trim().is_empty() {
            space = true;
            continue;
        }
        let leading = space || r.text.starts_with(char::is_whitespace);
        space = r.text.ends_with(char::is_whitespace);
        r.text = r.text.trim().replace(" \n", "\n").replace("\n ", "\n");
        if leading && let Some(last) = result.last_mut() {
            if !last.code {
                last.text.push(' ')
            } else if !r.code {
                r.text.insert(0, ' ')
            } else {
                result.push(Run {
                    text: " ".into(),
                    ..Default::default()
                })
            }
        }
        result.push(r)
    }
    result
}
fn inline(e: El) -> Vec<Run> {
    let mut runs = vec![];
    collect(e, Run::default(), &mut runs);
    normalized(runs)
}
fn image_bytes(src: &str, path: Option<&Path>) -> Option<Vec<u8>> {
    if src.starts_with("data:image/") {
        return base64::engine::general_purpose::STANDARD
            .decode(src.split_once(";base64,")?.1)
            .ok();
    }
    let root = path?.canonicalize().ok()?.parent()?.to_owned();
    let p = root.join(src.replace("%20", " ")).canonicalize().ok()?;
    if p.starts_with(root) && p.is_file() {
        fs::read(p).ok()
    } else {
        None
    }
}
fn grid(e: El) -> Result<Block> {
    let mut rows: Vec<Vec<Option<RichCell>>> = vec![];
    let mut heads = 0;
    let mut total = 0;
    for (i, tr) in e
        .select(&select("tr"))
        .filter(|t| {
            t.ancestors()
                .filter_map(El::wrap)
                .find(|a| a.value().name() == "table")
                == Some(e)
        })
        .enumerate()
    {
        let mut j = 0;
        let mut header = true;
        for cell in tr
            .child_elements()
            .filter(|c| matches!(c.value().name(), "td" | "th"))
        {
            header &= cell.value().name() == "th";
            let span = |name| {
                cell.attr(name)
                    .and_then(|x| x.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 1000)
            };
            let h = span("rowspan");
            let w = span("colspan");
            if rows.len() < i + h {
                rows.resize(i + h, vec![])
            }
            while rows[i].get(j).is_some_and(Option::is_some) {
                j += 1
            }
            let text = inline(cell);
            total += w * h * (text.iter().map(|r| r.text.len() + 80).sum::<usize>() + 32);
            anyhow::ensure!(
                total < 128_000_000 && rows.len() * (j + w) < 4_000_000,
                "oversized table"
            );
            for row in &mut rows[i..i + h] {
                if row.len() < j + w {
                    row.resize(j + w, None)
                }
                row[j..j + w].fill(Some(RichCell::default()))
            }
            rows[i][j] = Some(RichCell {
                runs: text,
                height: h,
                width: w,
            });
            j += w;
        }
        if header && heads == i && j > 0 {
            heads += 1
        }
    }
    let rows = rows
        .into_iter()
        .map(|r| r.into_iter().map(Option::unwrap_or_default).collect())
        .collect();
    Ok(Block::RichTable(rows, heads))
}
struct Walk<'a> {
    doc: &'a mut Document,
    path: Option<&'a Path>,
    blocks: Vec<Block>,
    markdown: bool,
}
impl Walk<'_> {
    fn flush(&mut self, s: &mut Vec<Run>) {
        let runs = normalized(std::mem::take(s));
        if !runs.is_empty() {
            self.blocks.push(Block::Inline(runs))
        }
    }
    fn visit(&mut self, e: El, level: usize) -> Result<()> {
        if hidden(e) {
            return Ok(());
        }
        let tag = e.value().name();
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let n = (tag.as_bytes()[1] - 48) as usize;
                self.blocks.push(if self.markdown {
                    Block::RichHeading(n, inline(e))
                } else {
                    Block::Heading(n, words(&raw(e)))
                })
            }
            "ol" | "ul" | "dl" => {
                let mut n = e
                    .attr("start")
                    .and_then(|x| x.parse::<i64>().ok())
                    .unwrap_or(1);
                for item in e.child_elements().filter(|a| !hidden(*a)) {
                    let kind = item.value().name();
                    let depth = level + usize::from(kind == "dd");
                    let marker = if tag == "ol" {
                        format!("{n}.")
                    } else {
                        "-".into()
                    };
                    n = n.saturating_add(1);
                    let definitions = kind == "dd" && item.select(&select("dl")).next().is_some();
                    let runs = if kind == "dt" {
                        vec![Run {
                            text: words(&raw(item)),
                            bold: true,
                            link: item
                                .select(&select("a[href]"))
                                .next()
                                .and_then(|a| a.attr("href"))
                                .map(String::from),
                            ..Default::default()
                        }]
                    } else {
                        inline(item)
                    };
                    if !runs.is_empty() && !definitions {
                        self.blocks.push(Block::RichList(depth, marker, runs))
                    }
                    for sub in item.select(&select("ol,ul,dl,pre,img,table")) {
                        if sub
                            .ancestors()
                            .filter_map(El::wrap)
                            .find(|x| matches!(x.value().name(), "li" | "dt" | "dd"))
                            == Some(item)
                        {
                            self.visit(sub, depth + usize::from(!definitions))?
                        }
                    }
                }
            }
            "table" | "figure" => {
                if let Some(c) = e
                    .child_elements()
                    .find(|c| matches!(c.value().name(), "caption" | "figcaption"))
                {
                    self.blocks.push(Block::Caption(words(&raw(c))))
                }
                if tag == "table" {
                    self.blocks.push(grid(e)?)
                } else {
                    for c in e.child_elements() {
                        if c.value().name() != "figcaption" {
                            self.visit(c, level)?
                        }
                    }
                }
            }
            "img" => {
                let b = e.attr("src").and_then(|src| image_bytes(src, self.path));
                self.blocks
                    .push(self.doc.picture(b.as_deref().unwrap_or_default()));
            }
            "pre" => {
                let source = raw(e);
                let code = if self.markdown {
                    source
                        .lines()
                        .skip_while(|s| s.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                        .trim_end()
                        .to_owned()
                } else {
                    source.trim().to_owned()
                };
                let lang = e
                    .child_elements()
                    .next()
                    .and_then(|c| c.attr("class"))
                    .and_then(|s| s.strip_prefix("language-"))
                    .unwrap_or(if code.starts_with("<?php") { "php" } else { "" });
                self.blocks.push(Block::Code(lang.into(), code))
            }
            "input" => {
                if let Some(t) = e.attr("placeholder") {
                    self.blocks.push(Block::Text(t.to_owned()))
                }
            }
            _ => {
                let mut s = vec![];
                for c in e.children() {
                    if let Some(t) = c.value().as_text() {
                        node_text(&mut s, &Run::default(), t)
                    } else if let Some(a) = El::wrap(c)
                        && !hidden(a)
                    {
                        if matches!(
                            a.value().name(),
                            "span"
                                | "a"
                                | "i"
                                | "b"
                                | "em"
                                | "del"
                                | "strong"
                                | "code"
                                | "kbd"
                                | "samp"
                                | "var"
                                | "small"
                                | "sub"
                                | "sup"
                                | "br"
                                | "q"
                                | "s"
                                | "abbr"
                                | "u"
                                | "mark"
                        ) && a.select(&select("img")).next().is_none()
                        {
                            collect(a, Run::default(), &mut s);
                        } else {
                            self.flush(&mut s);
                            self.visit(a, level)?
                        }
                    }
                }
                self.flush(&mut s)
            }
        }
        Ok(())
    }
}
pub fn read(d: &mut Document, source: &str, md: bool, path: Option<&Path>) -> Result<()> {
    let mut html = String::new();
    if md {
        use pulldown_cmark::{Options, Parser, html::push_html};
        push_html(
            &mut html,
            Parser::new_ext(
                source,
                Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
            ),
        )
    }
    let dom = Html::parse_document(if md { &html } else { source });
    let mut w = Walk {
        doc: d,
        path,
        blocks: vec![],
        markdown: md,
    };
    let body = dom.select(&select("body")).next().context("missing body")?;
    // Bound recursion even for adversarial markup.
    let mut depth = 0;
    for edge in body.traverse() {
        match edge {
            ego_tree::iter::Edge::Open(_) => depth += 1,
            _ => depth -= 1,
        }
        anyhow::ensure!(depth < 200, "HTML nesting limit")
    }
    w.visit(body, 0)?;
    let furniture_prefix = if md {
        0
    } else {
        w.blocks
            .iter()
            .position(|b| matches!(b, Block::Heading(..)))
            .unwrap_or(0)
    };
    w.doc.pages.push(Page {
        blocks: w.blocks,
        furniture_prefix,
        ..Default::default()
    });
    Ok(())
}
