//! Split the actual export, not a second Markdown parse. Structure comes from
//! AgentIndex. Byte spans refer to the original UTF-8, never normalized tokens.
use crate::{
    AddOptions, Error, Kind, Result,
    disk::{small, u32le},
    postings::Postings,
    storage::{self, BLOCK, View},
};
use docmill::AgentIndex;
use std::{collections::BTreeMap, ops::Range};

pub const WIDTH: usize = 64;
const TARGET: usize = 1200;
const TABLE_ROWS: usize = 8;

#[derive(Default)]
pub struct Built {
    pub lines: Vec<u8>,
    pub rows: Vec<u8>,
    pub prefixes: Vec<u8>,
    pub postings: Postings,
    pub words: u64,
}

// One fixed-width record per chunk, itself stored in compressed blocks.
// Headings are pointers to lines, not unbounded user strings.
pub struct Row {
    pub page: usize,
    pub words: u32,
    pub first: usize,
    pub last: usize,
    pub kind: Kind,
    pub ordinal: u32,
    pub body: Range<u32>,
    pub prefix: Range<u32>,
    pub headings: [u32; 6],
}

impl Row {
    pub fn get(v: View<'_>, id: u32) -> Result<Self> {
        if id == 0 || id as usize > v.record.info.chunks {
            return Err(Error::Range);
        }
        let i = (id - 1) as usize;
        let block = v.record.chunks.block(v, i / (BLOCK / WIDTH))?;
        Self::decode(&block, id)
    }

    pub fn decode(block: &[u8], id: u32) -> Result<Self> {
        let start = ((id - 1) as usize % (BLOCK / WIDTH)) * WIDTH;
        let bytes = block
            .get(start..start + WIDTH)
            .ok_or(Error::Corrupt("chunk offset"))?;
        let field = |i: usize| u32le(&bytes[i * 4..]);
        Ok(Self {
            page: field(0) as usize,
            words: field(1),
            first: field(2) as usize,
            last: field(3) as usize,
            kind: match field(4) {
                0 => Kind::Text,
                1 => Kind::Table,
                2 => Kind::Figure,
                _ => return Err(Error::Corrupt("chunk kind")),
            },
            ordinal: field(5),
            body: field(6)..field(7),
            prefix: field(8)..field(9),
            headings: std::array::from_fn(|n| field(10 + n)),
        })
    }

    fn encode(self, out: &mut Vec<u8>) -> Result<()> {
        let fields = [
            small(self.page)?,
            self.words,
            small(self.first)?,
            small(self.last)?,
            match self.kind {
                Kind::Text => 0,
                Kind::Table => 1,
                Kind::Figure => 2,
            },
            self.ordinal,
            self.body.start,
            self.body.end,
            self.prefix.start,
            self.prefix.end,
        ];
        for value in fields.into_iter().chain(self.headings) {
            out.extend(value.to_le_bytes())
        }
        Ok(())
    }
}

struct Builder<'a> {
    md: &'a str,
    offsets: Vec<usize>, // one-based, plus a sentinel
    pages: Vec<usize>,
    headings: [u32; 6],
    opts: &'a AddOptions,
    built: Built,
}

impl Builder<'_> {
    fn span(&self, first: usize, last: usize) -> Range<usize> {
        self.offsets[first]..self.offsets[last + 1] - 1
    }
    fn line(&self, n: usize) -> &str {
        &self.md[self.span(n, n)]
    }
    fn prefix(&mut self, caption: Option<&str>) -> Result<Range<u32>> {
        let start = small(self.built.prefixes.len())?;
        if let Some(cap) = caption {
            self.built.prefixes.extend_from_slice(cap.as_bytes());
            self.built.prefixes.extend_from_slice(b"\n\n");
        }
        Ok(start..small(self.built.prefixes.len())?)
    }

    fn emit(
        &mut self,
        lines: Range<usize>,
        body: Range<usize>,
        prefix: Range<u32>,
        kind: Kind,
        ordinal: u32,
    ) -> Result<()> {
        self.opts.check()?;
        let id = small(self.built.rows.len() / WIDTH + 1)?;
        let context =
            std::str::from_utf8(&self.built.prefixes[prefix.start as usize..prefix.end as usize])
                .unwrap();
        let mut parts = vec![context, &self.md[body.clone()]];
        for h in self.headings {
            if h > 0 && (h as usize) < lines.start {
                let label = &self.md[self.span(h as usize, h as usize)];
                parts.push(&label[..label.floor_char_boundary(512)]);
            }
        }
        let words = self.built.postings.add(id, &parts)?;
        self.built.words += words as u64;
        let row = Row {
            page: self.pages[lines.start],
            words,
            first: lines.start,
            last: lines.end - 1,
            kind,
            ordinal,
            body: small(body.start)?..small(body.end)?,
            prefix,
            headings: self.headings,
        };
        row.encode(&mut self.built.rows)
    }

    fn table(&mut self, t: &docmill::IndexTable) -> Result<()> {
        let ordinal = small(storage::ordinal(&t.id, "#/tables/")?)?;
        let first = t.first_line;
        let header_end = (first + 1).min(t.last_line);
        let cap = self.prefix(t.caption.as_deref())?;
        let header = &self.md[self.span(first, header_end)];
        self.built.prefixes.extend_from_slice(header.as_bytes());
        self.built.prefixes.push(b'\n');
        let repeated = cap.start..small(self.built.prefixes.len())?;
        let mut next = header_end + 1;
        let mut start = first;
        loop {
            let mut end = next;
            while end <= t.last_line && end - next < TABLE_ROWS {
                if end > next && self.span(next, end).len() > TARGET {
                    break;
                }
                end += 1;
            }
            let prefix = if start == first {
                cap.clone()
            } else {
                repeated.clone()
            };
            self.emit(
                start..end,
                self.span(start, end - 1),
                prefix,
                Kind::Table,
                ordinal,
            )?;
            if end > t.last_line {
                break;
            }
            next = end;
            start = end;
        }
        Ok(())
    }

    fn text(&mut self, first: usize, last: usize) -> Result<()> {
        let mut range = self.span(first, last);
        // Oversized single lines still have a precise line citation. Prefer a
        // word boundary and never cut a UTF-8 scalar or silently drop a suffix.
        while range.len() > TARGET && first == last {
            let s = &self.md[range.clone()];
            let max = s.floor_char_boundary(TARGET);
            let mut cut = s[..max]
                .rfind(char::is_whitespace)
                .filter(|n| *n > TARGET / 2)
                .unwrap_or(max);
            // Do not strand a numeric value just before a possible unit.
            // Move its entire final word to the next piece (including ±).
            let before = s[..cut].trim_end();
            if before.ends_with(|ch: char| ch.is_ascii_digit())
                && let Some(prev) = before.rfind(char::is_whitespace)
                && prev > TARGET / 2
            {
                cut = prev;
            }
            let end = range.start + cut;
            self.emit(first..last + 1, range.start..end, 0..0, Kind::Text, 0)?;
            range.start = end;
        }
        self.emit(first..last + 1, range, 0..0, Kind::Text, 0)
    }
}

enum Item<'a> {
    Heading(&'a docmill::IndexHeading),
    Table(&'a docmill::IndexTable),
    Figure(&'a docmill::IndexFigure),
    Skip,
}

pub fn build(md: &str, idx: &AgentIndex, opts: &AddOptions) -> Result<Built> {
    let n = idx.counts.lines;
    let mut offsets = vec![0];
    let mut pos = 0;
    for line in md.split_inclusive('\n') {
        offsets.push(pos);
        pos += line.len();
    }
    offsets.push(pos + usize::from(!md.ends_with('\n')));
    if offsets.len() != n + 2 {
        return Err(Error::Corrupt("line count"));
    }
    let mut pages = vec![1; n + 2];
    let mut events = BTreeMap::new();
    for (&p, r) in &idx.pages {
        if let Some(r) = r {
            pages[r.first_line..=r.last_line].fill(p);
            if md[offsets[r.first_line]..].starts_with(&format!("<!-- page: {p} -->")) {
                events.insert(r.first_line, Item::Skip);
            }
        }
    }
    let mut b = Builder {
        md,
        offsets,
        pages,
        headings: [0; 6],
        opts,
        built: Built::default(),
    };
    for i in 1..=n + 1 {
        b.built.lines.extend(small(b.offsets[i])?.to_le_bytes());
        b.built.lines.extend(small(b.pages[i])?.to_le_bytes());
    }
    for h in &idx.headings {
        events.insert(h.line, Item::Heading(h));
    }
    for t in &idx.tables {
        events.insert(t.first_line, Item::Table(t));
    }
    for f in &idx.figures {
        events.insert(f.first_line, Item::Figure(f));
    }
    // Captions precede their object, but are outside its indexed line range.
    // Keep them with it. Only suppress a standalone exact rendered duplicate.
    for (line, caption) in idx
        .tables
        .iter()
        .map(|t| (t.first_line, &t.caption))
        .chain(idx.figures.iter().map(|f| (f.first_line, &f.caption)))
    {
        if let Some(caption) = caption
            && line > 2
            && b.pages[line - 2] == b.pages[line]
            && b.line(line - 1).is_empty()
            && b.line(line - 2).replace("\\_", "_") == *caption
        {
            events.entry(line - 2).or_insert(Item::Skip);
        }
    }
    let mut i = 1;
    while i <= n {
        match events.get(&i) {
            Some(Item::Skip) => {
                i += 1;
                continue;
            }
            Some(Item::Heading(h)) => {
                let level = h.level.clamp(1, 6) - 1;
                b.headings[level..].fill(0);
                b.headings[level] = small(i)?;
            }
            Some(Item::Table(t)) => {
                b.table(t)?;
                i = t.last_line + 1;
                continue;
            }
            Some(Item::Figure(f)) => {
                let prefix = b.prefix(f.caption.as_deref())?;
                let ordinal = small(storage::ordinal(&f.id, "#/pictures/")?)?;
                b.emit(
                    i..f.last_line + 1,
                    b.span(i, f.last_line),
                    prefix,
                    Kind::Figure,
                    ordinal,
                )?;
                i = f.last_line + 1;
                continue;
            }
            None => {}
        }
        if b.line(i).trim().is_empty() {
            i += 1;
            continue;
        }
        let mut end = i;
        while end < n
            && b.pages[end + 1] == b.pages[i]
            && !events.contains_key(&(end + 1))
            && b.span(i, end + 1).len() <= TARGET
        {
            end += 1;
        }
        let mut last = end;
        while last > i && b.line(last).trim().is_empty() {
            last -= 1;
        }
        b.text(i, last)?;
        i = end + 1;
    }
    Ok(b.built)
}
