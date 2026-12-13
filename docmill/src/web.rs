use super::*;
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
fn inline(e: El) -> String {
    let mut s = String::new();
    for c in e.children() {
        if let Some(t) = c.value().as_text() {
            s += &escape(t)
        } else if let Some(a) = El::wrap(c)
            && !hidden(a)
        {
            s += &formatted(a);
        }
    }
    s
}
fn formatted(a: El) -> String {
    match a.value().name() {
        "br" => "\u{1e}".into(),
        "code" | "kbd" | "samp" => {
            let t = raw(a);
            let f = fence(&t, 1);
            format!("{f}{t}{f}")
        }
        "strong" | "b" => {
            let t = inline(a);
            let t = t.trim();
            if t.starts_with("**") && t.ends_with("**") {
                t.into()
            } else {
                format!("**{t}**")
            }
        }
        "em" | "i" | "var" => format!("*{}*", inline(a).trim()),
        "del" | "s" => format!("~~{}~~", inline(a).trim()),
        "q" => format!("“{}”", inline(a)),
        "a" if a.attr("href").is_some() => format!(
            "[{}]({})",
            inline(a).trim(),
            a.attr("href").unwrap().replace(' ', "%20")
        ),
        "ul" | "ol" | "dl" | "table" | "figure" | "img" | "pre" => "".into(),
        "p" | "div" => format!(" {} ", inline(a)),
        _ => inline(a),
    }
}
fn clean(s: &str) -> String {
    words(s).replace('\u{1e}', "  \n").replace(['—', '–'], "-")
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
    let mut rows: Vec<Vec<Option<String>>> = vec![];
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
            let text = clean(&inline(cell));
            total += w * h * (text.len() + 32);
            anyhow::ensure!(
                total < 128_000_000 && rows.len() * (j + w) < 4_000_000,
                "oversized table"
            );
            for row in &mut rows[i..i + h] {
                if row.len() < j + w {
                    row.resize(j + w, None)
                }
                row[j..j + w].fill(Some(text.clone()))
            }
            j += w;
        }
        if header && heads == i && j > 0 {
            heads += 1
        }
    }
    let mut rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|r| r.into_iter().map(Option::unwrap_or_default).collect())
        .collect();
    if heads > 1 {
        let header = (0..rows[..heads].iter().map(Vec::len).max().unwrap())
            .map(|j| {
                let mut v: Vec<_> = rows[..heads]
                    .iter()
                    .filter_map(|r| r.get(j))
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .collect();
                v.dedup();
                v.join(" - ")
            })
            .collect();
        rows.splice(..heads, [header]);
    }
    Ok(Block::Table(rows))
}
struct Walk<'a> {
    doc: &'a mut Document,
    path: Option<&'a Path>,
    blocks: Vec<Block>,
}
impl Walk<'_> {
    fn flush(&mut self, s: &mut String) {
        let t = clean(s);
        s.clear();
        if !t.is_empty() {
            self.blocks.push(Block::Text(t))
        }
    }
    fn visit(&mut self, e: El, level: usize) -> Result<()> {
        if hidden(e) {
            return Ok(());
        }
        let tag = e.value().name();
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.blocks.push(Block::Heading(
                (tag.as_bytes()[1] - 48) as usize,
                clean(&inline(e)),
            )),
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
                    let mut text = clean(&inline(item));
                    if kind == "dt" {
                        let label = escape(&words(&raw(item)));
                        text = if let Some(url) = item
                            .select(&select("a[href]"))
                            .next()
                            .and_then(|a| a.attr("href"))
                        {
                            format!("[**{label}**]({url})")
                        } else {
                            format!("**{label}**")
                        }
                    }
                    if !text.is_empty() {
                        self.blocks.push(Block::List {
                            depth,
                            marker,
                            text,
                        })
                    }
                    for sub in item.select(&select("ol,ul,dl,pre,img,table")) {
                        if sub
                            .ancestors()
                            .filter_map(El::wrap)
                            .find(|x| matches!(x.value().name(), "li" | "dt" | "dd"))
                            == Some(item)
                        {
                            self.visit(sub, depth + 1)?
                        }
                    }
                }
            }
            "table" | "figure" => {
                if let Some(c) = e
                    .child_elements()
                    .find(|c| matches!(c.value().name(), "caption" | "figcaption"))
                {
                    self.blocks.push(Block::Caption(clean(&inline(c))))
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
                let code = raw(e).trim_matches('\n').to_string();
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
                    self.blocks.push(Block::Text(escape(t)))
                }
            }
            _ => {
                let mut s = String::new();
                for c in e.children() {
                    if let Some(t) = c.value().as_text() {
                        s += &escape(t)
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
                            s += &formatted(a);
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
    if !md
        && let Some(i) = w
            .blocks
            .iter()
            .position(|b| matches!(b, Block::Heading(..)))
    {
        w.blocks.drain(..i);
    }
    w.doc.pages.push(Page {
        blocks: w.blocks,
        ..Default::default()
    });
    Ok(())
}
