//! Global chunk BM25. Two streaming passes bound memory even for a word
//! occurring in every chunk of every document.
use crate::{
    DocId, Error, Kind, Library, Result,
    chunk::{Row, WIDTH},
    postings::Cursor,
    storage::{BLOCK, View},
    token::tokenize,
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::{Ordering, Reverse},
    collections::BinaryHeap,
    ops::RangeInclusive,
};

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub doc: Option<DocId>,
    pub pages: Option<RangeInclusive<usize>>,
    pub kind: Option<Kind>,
    /// Number of results, at most 1000. Defaults to five.
    pub limit: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            doc: None,
            pages: None,
            kind: None,
            limit: 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    pub doc_id: DocId,
    pub name: String,
    pub chunk_id: u32,
    pub kind: Kind,
    pub item_id: Option<String>,
    pub page: usize,
    pub first_line: usize,
    pub last_line: usize,
    pub heading_path: Vec<String>,
    pub snippet: String,
    pub score: f64,
}

/// Extension point for alternative ranking, including an external vector index.
/// Index chunks 1..=DocumentInfo.chunks and use [Library::resolve_hit] to
/// restore the same citations, metadata and snippets as lexical search.
pub trait Retriever {
    fn search(&self, library: &Library, query: &str, opts: &SearchOptions) -> Result<Vec<Hit>>;
}

/// Lexical ranker with k1 = 0.6 and b = 0.2.
pub struct Bm25;

impl Library {
    pub fn search(&self, query: &str, opts: &SearchOptions) -> Result<Vec<Hit>> {
        Bm25.search(self, query, opts)
    }

    /// Resolve a (document, chunk, score) from another ranker. Pass an empty
    /// query to get the leading text instead of a lexical snippet.
    pub fn resolve_hit(
        &self,
        doc_id: DocId,
        chunk_id: u32,
        score: f64,
        query: &str,
    ) -> Result<Hit> {
        if !score.is_finite() {
            return Err(Error::Invalid("non-finite score"));
        }
        let store = self.snapshot()?;
        let doc = store.get(doc_id)?;
        make_hit(doc.view(&store.file), chunk_id, score, &terms(query)?)
    }
}

fn terms(query: &str) -> Result<Vec<String>> {
    if query.len() > 4096 {
        return Err(Error::Limit("query exceeds 4096 bytes"));
    }
    let mut keys = Vec::new();
    tokenize(query, true, |s| keys.push(s.to_owned()));
    keys.sort_unstable();
    keys.dedup();
    if keys.len() > 64 {
        return Err(Error::Limit("more than 64 distinct query terms"));
    }
    Ok(keys)
}

#[derive(Clone, Copy)]
struct Candidate {
    score: f64,
    doc: DocId,
    id: u32,
}
impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| other.doc.cmp(&self.doc))
            .then_with(|| other.id.cmp(&self.id))
    }
}
impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Candidate {}

// Long rows carry exact identifiers just once. Use modest length
// normalization and saturate repetition quickly so matching several distinct
// terms matters more than repeating a single term in a short paragraph.
const K1: f64 = 0.6;
const B: f64 = 0.2;

impl Retriever for Bm25 {
    fn search(&self, lib: &Library, query: &str, opts: &SearchOptions) -> Result<Vec<Hit>> {
        if opts.limit > 1000 {
            return Err(Error::Limit("search limit exceeds 1000"));
        }
        if opts
            .pages
            .as_ref()
            .is_some_and(|p| p.is_empty() || *p.start() == 0)
            || opts.doc == Some(0)
        {
            return Err(Error::Range);
        }
        let keys = terms(query)?;
        if opts.limit == 0 || keys.is_empty() {
            return Ok(vec![]);
        }
        let store = lib.snapshot()?;
        let mut chunks = 0f64;
        let mut length = 0f64;
        let mut counts = vec![0f64; keys.len()];
        // Compute corpus-wide document frequencies before applying filters.
        // No per-file locations are retained across this pass.
        store.visit(|doc| {
            chunks += doc.info.chunks as f64;
            length += doc.words as f64;
            let view = doc.view(&store.file);
            for (key, df) in keys.iter().zip(&mut counts) {
                if let Some(loc) = doc.terms.lookup(view, key)? {
                    *df += loc.df as f64;
                }
            }
            Ok(())
        })?;
        if chunks == 0. || length == 0. {
            return Ok(vec![]);
        }
        let avg = length / chunks;
        let weights: Vec<_> = counts
            .iter()
            .map(|df| ((chunks + 1.) / (df + 0.5)).ln())
            .collect();
        let mut top = BinaryHeap::with_capacity(opts.limit + 1);
        store.visit(|doc| {
            if opts.doc.is_some_and(|id| id != doc.info.id) {
                return Ok(());
            }
            let v = doc.view(&store.file);
            let mut cursors = Vec::new();
            for (key, weight) in keys.iter().zip(&weights) {
                if let Some(loc) = doc.terms.lookup(v, key)? {
                    cursors.push(Cursor::new(&store.file, loc, *weight)?);
                }
            }
            let mut block = Vec::new();
            let mut number = None;
            // A document-at-a-time merge needs one chunk block and one cursor
            // per term, not an accumulator per matching chunk.
            while let Some(id) = cursors.iter().map(|c| c.id).filter(|id| *id != 0).min() {
                let i = (id - 1) as usize / (BLOCK / WIDTH);
                if number != Some(i) {
                    block = doc.chunks.block(v, i)?;
                    number = Some(i);
                }
                let row = Row::decode(&block, id)?;
                let norm = K1 * (1. - B + B * row.words as f64 / avg);
                let mut score = 0.0;
                for c in cursors.iter_mut().filter(|c| c.id == id) {
                    let tf = c.tf as f64;
                    score += c.weight * tf * (1. + K1) / (tf + norm);
                    c.advance(&store.file)?;
                }
                if opts.kind.is_some_and(|k| k != row.kind)
                    || opts.pages.as_ref().is_some_and(|p| !p.contains(&row.page))
                {
                    continue;
                }
                let candidate = Candidate {
                    score,
                    doc: doc.info.id,
                    id,
                };
                if top.len() < opts.limit {
                    top.push(Reverse(candidate))
                } else if candidate > top.peek().unwrap().0 {
                    *top.peek_mut().unwrap() = Reverse(candidate);
                }
            }
            Ok(())
        })?;
        top.into_sorted_vec()
            .into_iter()
            .map(|Reverse(c)| {
                let doc = store.get(c.doc)?;
                make_hit(doc.view(&store.file), c.id, c.score, &keys)
            })
            .collect()
    }
}

fn make_hit(view: View<'_>, id: u32, score: f64, keys: &[String]) -> Result<Hit> {
    let row = Row::get(view, id)?;
    let item_id = match row.kind {
        Kind::Text => None,
        Kind::Table => Some(format!("#/tables/{}", row.ordinal)),
        Kind::Figure => Some(format!("#/pictures/{}", row.ordinal)),
    };
    let headings = row
        .headings
        .into_iter()
        .filter(|h| *h != 0)
        .map(|h| view.heading(h))
        .collect::<Result<Vec<_>>>()?;
    let (data, truncated) = view.content(&row, BLOCK)?;
    Ok(Hit {
        doc_id: view.record.info.id,
        name: view.record.info.name.clone(),
        chunk_id: id,
        kind: row.kind,
        item_id,
        page: row.page,
        heading_path: headings,
        first_line: row.first,
        last_line: row.last,
        snippet: snippet(&data, truncated, keys),
        score,
    })
}

// Prefer a short window containing distinct matched terms over the start of
// a long paragraph or the same header repeated in every table chunk.
fn snippet(text: &str, truncated: bool, keys: &[String]) -> String {
    const WINDOW: usize = 276;
    let mut best = 0;
    let mut chosen = 0..text.floor_char_boundary(WINDOW);
    let mut start = 0;
    if text.len() > WINDOW && !keys.is_empty() {
        loop {
            let end = text.floor_char_boundary(start + WINDOW);
            let mut mask = 0u64;
            tokenize(&text[start..end], false, |term| {
                if let Ok(i) = keys.binary_search_by(|k| k.as_str().cmp(term)) {
                    mask |= 1 << i;
                }
            });
            if mask.count_ones() > best {
                best = mask.count_ones();
                chosen = start..end;
            }
            if end == text.len() || best as usize == keys.len() {
                break;
            }
            start = text.ceil_char_boundary(start + WINDOW / 2);
        }
    }
    let part = &text[chosen.clone()];
    let clean = part
        .replace("\\_", "_")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{}{}{}",
        if chosen.start > 0 { "…" } else { "" },
        clean,
        if truncated || chosen.end < text.len() {
            "…"
        } else {
            ""
        }
    )
}
