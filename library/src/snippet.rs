//! Choose one readable row, label association or prose excerpt. A single
//! table cell can be bigger than a text block. Scan overlapping bounded
//! fragments so a match at its far end can still be quoted.
use crate::{
    Kind, Result,
    chunk::Row,
    storage::{self, BLOCK, View},
    token::tokenize,
};

const WIDTH: usize = 272;

#[derive(Default)]
struct Best {
    rank: (u32, bool),
    excerpt: String,
}

impl Best {
    fn consider(&mut self, line: &str, keys: &[String], body: bool) {
        let line = line.trim();
        if line.is_empty()
            || line == "<!-- image -->"
            || (line.starts_with('|') && line.bytes().all(|b| matches!(b, b'|' | b' ' | b'-')))
        {
            return;
        }
        let mut i = 0;
        loop {
            let end = line.floor_char_boundary(i + WIDTH);
            let part = &line[i..end];
            let mut matched = 0u64;
            if !keys.is_empty() {
                tokenize(part, false, |term| {
                    if let Ok(n) = keys.binary_search_by(|k| k.as_str().cmp(term)) {
                        matched |= 1 << n;
                    }
                });
            }
            let rank = (matched.count_ones(), body);
            if self.excerpt.is_empty() || rank > self.rank {
                self.rank = rank;
                let clean = part
                    .replace("\\_", "_")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                self.excerpt = format!(
                    "{}{}{}",
                    if i > 0 { "…" } else { "" },
                    clean,
                    if end < line.len() { "…" } else { "" }
                );
            }
            if end == line.len() || self.complete(keys) {
                break;
            }
            i = line.ceil_char_boundary(i + WIDTH / 2);
        }
    }
    fn complete(&self, keys: &[String]) -> bool {
        self.rank == (keys.len() as u32, true)
    }
}

pub fn select(v: View<'_>, row: &Row, keys: &[String]) -> Result<String> {
    let mut best = Best::default();
    let mut caption = None;
    for (blob, mut span, body) in [
        (v.record.prefixes, row.prefix.clone(), false),
        (v.record.markdown, row.body.clone(), true),
    ] {
        while !span.is_empty() && !best.complete(keys) {
            let bytes = blob.bytes(v, span.clone(), BLOCK)?;
            let more = bytes.len() < span.len();
            let fragment = storage::text(bytes, more)?;
            if !body && row.kind == Kind::Figure && caption.is_none() {
                caption = fragment
                    .lines()
                    .next()
                    .filter(|s| s.len() <= 128)
                    .map(String::from);
            }
            for line in fragment.lines() {
                best.consider(line, keys, body);
                if best.complete(keys) {
                    break;
                }
            }
            if !more {
                break;
            }
            span.start += fragment.floor_char_boundary(fragment.len() - WIDTH) as u32;
        }
    }
    if let Some(caption) = caption
        && best.rank.1
        && caption.len() + best.excerpt.len() <= WIDTH
    {
        return Ok(format!("{caption}  {}", best.excerpt));
    }
    if best.excerpt.is_empty() && row.kind == Kind::Figure {
        return Ok("<!-- image -->".to_owned());
    }
    Ok(best.excerpt)
}
