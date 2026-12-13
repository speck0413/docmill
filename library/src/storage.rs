//! Document-local compressed columns. A Blob is a virtual byte array.
//! Its directory lives on disk, even for a single very large document.
use crate::{
    AddOptions, DocumentInfo, Error, Passage, Read, Result, chunk,
    disk::{at, small, u32le},
};
use docmill::{AgentIndex, LineRange};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};
use serde::{Deserialize, Serialize};
use std::{fs::File, ops::Range};

pub const BLOCK: usize = 16 * 1024;
#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct Blob {
    dir: u32,
    pub len: u32,
}

#[derive(Serialize, Deserialize)]
pub struct Record {
    pub info: DocumentInfo,
    pub base: u64,
    pub markdown: Blob,
    pub index: Blob,
    lines: Blob,
    pages: Blob,
    tables: Blob,
    figures: Blob,
    pub chunks: Blob,
    pub prefixes: Blob,
    pub terms: crate::postings::Dictionary,
    pub words: u64,
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub file: &'a File,
    pub record: &'a Record,
}

impl Blob {
    pub fn write(dst: &mut Vec<u8>, bytes: &[u8], opts: &AddOptions) -> Result<Self> {
        let len = small(bytes.len())?;
        let mut directory = Vec::new();
        for block in bytes.chunks(BLOCK) {
            opts.check()?;
            let compressed = compress_to_vec(block, 5);
            directory.extend(small(dst.len())?.to_le_bytes());
            directory.extend(small(compressed.len())?.to_le_bytes());
            directory.extend(crc32fast::hash(&compressed).to_le_bytes());
            dst.extend(compressed);
        }
        let dir = small(dst.len())?;
        dst.extend(directory);
        Ok(Self { dir, len })
    }

    pub fn block(self, v: View<'_>, i: usize) -> Result<Vec<u8>> {
        if i >= (self.len as usize).div_ceil(BLOCK) {
            return Err(Error::Corrupt("invalid block number"));
        }
        let mut entry = [0; 12];
        at(
            v.file,
            v.record.base + self.dir as u64 + (i * 12) as u64,
            &mut entry,
        )?;
        let start = u32le(&entry);
        let len = u32le(&entry[4..]) as usize;
        if len > 2 * BLOCK || start as u64 + len as u64 > self.dir as u64 {
            return Err(Error::Corrupt("invalid compressed block size"));
        }
        let mut data = vec![0; len];
        at(v.file, v.record.base + start as u64, &mut data)?;
        if crc32fast::hash(&data) != u32le(&entry[8..]) {
            return Err(Error::Corrupt("block checksum"));
        }
        let raw =
            decompress_to_vec_with_limit(&data, BLOCK).map_err(|_| Error::Corrupt("DEFLATE"))?;
        if raw.len() != (self.len as usize - i * BLOCK).min(BLOCK) {
            return Err(Error::Corrupt("block length"));
        }
        Ok(raw)
    }

    pub fn bytes(self, v: View<'_>, range: Range<u32>, cap: usize) -> Result<Vec<u8>> {
        if range.start > range.end || range.end > self.len {
            return Err(Error::Corrupt("invalid byte range"));
        }
        let mut offset = range.start as usize;
        let end = (range.end as usize).min(offset.saturating_add(cap));
        let mut out = Vec::new();
        while offset < end {
            let block = self.block(v, offset / BLOCK)?;
            let from = offset % BLOCK;
            let size = (block.len() - from).min(end - offset);
            out.extend_from_slice(&block[from..from + size]);
            offset += size;
        }
        Ok(out)
    }

    pub fn all(self, v: View<'_>) -> Result<Vec<u8>> {
        self.bytes(v, 0..self.len, usize::MAX)
    }

    fn pair(self, v: View<'_>, i: usize) -> Result<(u32, u32)> {
        if i >= self.len as usize / 8 {
            return Err(Error::Range);
        }
        let data = self.block(v, i * 8 / BLOCK)?;
        let offset = i * 8 % BLOCK;
        Ok((u32le(&data[offset..]), u32le(&data[offset + 4..])))
    }
}

pub fn ordinal(id: &str, prefix: &str) -> Result<usize> {
    let digits = id.strip_prefix(prefix).unwrap_or(id);
    if !digits.bytes().all(|ch| ch.is_ascii_digit()) {
        return Err(Error::Range);
    }
    digits.parse().map_err(|_| Error::Range)
}

fn spans(items: impl Iterator<Item = (usize, usize, usize)>) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    for (i, first, last) in items {
        let start = i.checked_mul(8).ok_or(Error::Range)?;
        if start >= u32::MAX as usize - 8 {
            return Err(Error::Limit("item directory too large"));
        }
        if start + 8 > data.len() {
            data.resize(start + 8, 0)
        }
        data[start..start + 4].copy_from_slice(&small(first)?.to_le_bytes());
        data[start + 4..start + 8].copy_from_slice(&small(last)?.to_le_bytes());
    }
    Ok(data)
}

impl Record {
    pub fn pack(
        info: DocumentInfo,
        md: &str,
        idx: &AgentIndex,
        opts: &AddOptions,
    ) -> Result<(Self, Vec<u8>)> {
        small(md.len().saturating_add(1))?;
        let mut data = Vec::new();
        let mut store = |bytes: &[u8]| Blob::write(&mut data, bytes, opts);
        let markdown = store(md.as_bytes())?;
        let index = store(&serde_json::to_vec(idx)?)?;
        let pages = store(&spans(idx.pages.iter().map(|(p, r)| {
            let range = r.unwrap_or(LineRange {
                first_line: 0,
                last_line: 0,
            });
            (p - 1, range.first_line, range.last_line)
        }))?)?;
        let tables = store(&spans(
            idx.tables
                .iter()
                .map(|t| Ok((ordinal(&t.id, "#/tables/")?, t.first_line, t.last_line)))
                .collect::<Result<Vec<_>>>()?
                .into_iter(),
        )?)?;
        let figures = store(&spans(
            idx.figures
                .iter()
                .map(|f| Ok((ordinal(&f.id, "#/pictures/")?, f.first_line, f.last_line)))
                .collect::<Result<Vec<_>>>()?
                .into_iter(),
        )?)?;
        let built = chunk::build(md, idx, opts)?;
        let lines = store(&built.lines)?;
        let chunks = store(&built.rows)?;
        let prefixes = store(&built.prefixes)?;
        let terms = built.postings.write(&mut data, opts)?;
        small(data.len())?;
        let mut record = Self {
            info,
            base: 0,
            markdown,
            index,
            lines,
            pages,
            tables,
            figures,
            chunks,
            prefixes,
            terms,
            words: built.words,
        };
        record.info.chunks = built.rows.len() / chunk::WIDTH;
        Ok((record, data))
    }

    pub fn view<'a>(&'a self, file: &'a File) -> View<'a> {
        View { file, record: self }
    }
}

// Only the very last scalar may have been cut by the caller's byte cap.
pub fn text(mut bytes: Vec<u8>, truncated: bool) -> Result<String> {
    if let Err(e) = std::str::from_utf8(&bytes) {
        if !truncated || e.error_len().is_some() {
            return Err(Error::Corrupt("invalid UTF-8"));
        }
        bytes.truncate(e.valid_up_to());
    }
    String::from_utf8(bytes).map_err(|_| Error::Corrupt("invalid UTF-8"))
}

impl View<'_> {
    fn lines(self, first: usize, last: usize) -> Result<(usize, Range<u32>)> {
        if first == 0 || last < first {
            return Err(Error::Range);
        }
        let (start, page) = self.record.lines.pair(self, first - 1)?;
        let (end, _) = self.record.lines.pair(self, last)?;
        Ok((
            page as usize,
            start..end.checked_sub(1).ok_or(Error::Range)?,
        ))
    }

    pub fn heading(self, number: u32) -> Result<String> {
        let (_, range) = self.lines(number as usize, number as usize)?;
        let md = self.record.markdown.bytes(self, range, 512)?;
        Ok(text(md, true)?
            .trim_start_matches('#')
            .trim_start()
            .to_owned())
    }

    pub fn content(self, row: &chunk::Row, cap: usize) -> Result<(String, bool)> {
        let mut data = self.record.prefixes.bytes(self, row.prefix.clone(), cap)?;
        data.extend(
            self.record
                .markdown
                .bytes(self, row.body.clone(), cap - data.len())?,
        );
        let truncated = (data.len() as u64) < (row.prefix.len() as u64 + row.body.len() as u64);
        Ok((text(data, truncated)?, truncated))
    }

    pub fn read(self, selector: Read<'_>, cap: usize) -> Result<Passage> {
        let rec = self.record;
        let doc_id = rec.info.id;
        let (first_line, last_line) = match selector {
            Read::Page(p) => {
                let (a, b) = rec
                    .pages
                    .pair(self, p.checked_sub(1).ok_or(Error::Range)?)?;
                if a == 0 && b == 0 {
                    return Ok(Passage {
                        doc_id,
                        page: p,
                        first_line: 0,
                        last_line: 0,
                        text: String::new(),
                        truncated: false,
                    });
                }
                (a as usize, b as usize)
            }
            Read::Lines(a, b) => (a, b),
            Read::Table(id) | Read::Figure(id) => {
                let (column, prefix) = if matches!(selector, Read::Table(_)) {
                    (rec.tables, "#/tables/")
                } else {
                    (rec.figures, "#/pictures/")
                };
                let (a, b) = column.pair(self, ordinal(id, prefix)?)?;
                (a as usize, b as usize)
            }
            Read::Chunk(id) => {
                let row = chunk::Row::get(self, id)?;
                let (text, truncated) = self.content(&row, cap)?;
                return Ok(Passage {
                    doc_id,
                    page: row.page,
                    first_line: row.first,
                    last_line: row.last,
                    text,
                    truncated,
                });
            }
        };
        let (page, range) = self.lines(first_line, last_line)?;
        let truncated = range.len() > cap;
        let bytes = rec.markdown.bytes(self, range, cap)?;
        Ok(Passage {
            doc_id,
            page,
            first_line,
            last_line,
            text: text(bytes, truncated)?,
            truncated,
        })
    }
}
