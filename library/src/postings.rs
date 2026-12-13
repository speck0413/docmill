//! Document-local inverted lists. A lookup reads one small bucket, then streams
//! sorted (chunk delta, frequency) pairs. Hash collisions compare the full key.
use crate::{
    AddOptions, Error, Result,
    disk::{at, small, u32le},
    storage::View,
    token::tokenize,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs::File};

const BUCKET_LIMIT: usize = 64 * 1024;

#[derive(Default)]
struct List {
    last: u32,
    count: u32,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub struct Postings(HashMap<String, List>);

#[derive(Serialize, Deserialize)]
pub struct Dictionary {
    dir: u32,
    buckets: u32,
}

fn varint(mut n: u32, dst: &mut Vec<u8>) {
    while n >= 128 {
        dst.push(n as u8 | 128);
        n >>= 7
    }
    dst.push(n as u8);
}

impl Postings {
    pub fn add(&mut self, id: u32, parts: &[&str]) -> Result<u32> {
        let mut counts = HashMap::<String, usize>::new();
        let mut words = 0;
        for part in parts {
            tokenize(part, false, |term| {
                words += 1;
                if let Some(count) = counts.get_mut(term) {
                    *count += 1
                } else {
                    counts.insert(term.to_owned(), 1);
                }
            });
        }
        for (term, tf) in counts {
            let list = self.0.entry(term).or_default();
            // A singleton uses just one byte for a gap of at most 63.
            let gap = id - list.last;
            varint((gap << 1) | u32::from(tf != 1), &mut list.bytes);
            if tf != 1 {
                varint(small(tf)?, &mut list.bytes)
            }
            list.last = id;
            list.count += 1;
        }
        small(words)
    }

    pub fn write(self, dst: &mut Vec<u8>, opts: &AddOptions) -> Result<Dictionary> {
        let buckets = small(self.0.len().div_ceil(12).max(1))?;
        let mut groups: Vec<_> = (0..buckets).map(|_| Vec::new()).collect();
        for (term, list) in self.0 {
            let slot = crc32fast::hash(term.as_bytes()) % buckets;
            groups[slot as usize].push((term, list));
        }
        let mut dir = Vec::new();
        for mut group in groups {
            opts.check()?;
            group.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            let mut buf = Vec::new();
            for (term, list) in group {
                buf.push(term.len() as u8);
                buf.extend(term.as_bytes());
                buf.extend(list.count.to_le_bytes());
                buf.extend(small(dst.len())?.to_le_bytes());
                buf.extend(small(list.bytes.len())?.to_le_bytes());
                buf.extend(crc32fast::hash(&list.bytes).to_le_bytes());
                dst.extend(list.bytes);
            }
            if buf.len() > BUCKET_LIMIT {
                return Err(Error::Limit("term bucket overflow"));
            }
            dir.extend(small(dst.len())?.to_le_bytes());
            dir.extend(small(buf.len())?.to_le_bytes());
            dir.extend(crc32fast::hash(&buf).to_le_bytes());
            dst.extend(buf);
        }
        let start = small(dst.len())?;
        dst.extend(dir);
        Ok(Dictionary {
            dir: start,
            buckets,
        })
    }
}

pub struct Location {
    pub df: u32,
    pos: u64,
    len: u32,
    crc: u32,
}

impl Dictionary {
    pub fn lookup(&self, v: View<'_>, term: &str) -> Result<Option<Location>> {
        if self.buckets == 0 {
            return Err(Error::Corrupt("empty term directory"));
        }
        let slot = crc32fast::hash(term.as_bytes()) % self.buckets;
        let base = v.record.base;
        let mut addr = [0; 12];
        at(v.file, base + self.dir as u64 + 12 * slot as u64, &mut addr)?;
        let pos = u32le(&addr) as u64;
        let len = u32le(&addr[4..]) as usize;
        if len > BUCKET_LIMIT || pos + len as u64 > self.dir as u64 {
            return Err(Error::Corrupt("dictionary pointer"));
        }
        let mut bucket = vec![0; len];
        at(v.file, base + pos, &mut bucket)?;
        if crc32fast::hash(&bucket) != u32le(&addr[8..]) {
            return Err(Error::Corrupt("dictionary checksum"));
        }
        let mut s = bucket.as_slice();
        while !s.is_empty() {
            let n = s[0] as usize;
            if n == 0 || s.len() < n + 17 {
                return Err(Error::Corrupt("dictionary entry"));
            }
            let key = &s[1..=n];
            s = &s[1 + n..];
            if key == term.as_bytes() {
                let df = u32le(s);
                let start = u32le(&s[4..]) as u64;
                let len = u32le(&s[8..]);
                if df == 0 || df as usize > v.record.info.chunks || start + len as u64 > pos {
                    return Err(Error::Corrupt("postings pointer"));
                }
                return Ok(Some(Location {
                    df,
                    pos: base + start,
                    len,
                    crc: u32le(&s[12..]),
                }));
            }
            s = &s[16..];
        }
        Ok(None)
    }
}

pub struct Cursor {
    list: Location,
    buf: [u8; 1024],
    start: usize,
    end: usize,
    hash: crc32fast::Hasher,
    pub id: u32,
    pub tf: u32,
    pub weight: f64,
}

impl Cursor {
    pub fn new(file: &File, list: Location, weight: f64) -> Result<Self> {
        let mut c = Self {
            list,
            buf: [0; 1024],
            start: 0,
            end: 0,
            hash: crc32fast::Hasher::new(),
            id: 0,
            tf: 0,
            weight,
        };
        c.advance(file)?;
        Ok(c)
    }
    fn number(&mut self, file: &File) -> Result<u32> {
        let mut value = 0u32;
        for shift in (0..32).step_by(7) {
            if self.start == self.end {
                let n = self.buf.len().min(self.list.len as usize);
                if n == 0 {
                    return Err(Error::Corrupt("short inverted list"));
                }
                at(file, self.list.pos, &mut self.buf[..n])?;
                self.hash.update(&self.buf[..n]);
                self.list.len -= n as u32;
                self.list.pos += n as u64;
                self.start = 0;
                self.end = n;
            }
            let b = self.buf[self.start];
            self.start += 1;
            if shift == 28 && b > 15 {
                break;
            }
            value |= ((b & 127) as u32) << shift;
            if b < 128 {
                return Ok(value);
            }
        }
        Err(Error::Corrupt("oversized varint"))
    }

    pub fn advance(&mut self, file: &File) -> Result<()> {
        if self.list.df == 0 {
            if self.list.len != 0
                || self.start != self.end
                || self.hash.clone().finalize() != self.list.crc
            {
                return Err(Error::Corrupt("inverted list checksum or count"));
            }
            self.id = 0;
            return Ok(());
        }
        let code = self.number(file)?;
        let delta = code >> 1;
        self.tf = if code & 1 == 0 { 1 } else { self.number(file)? };
        if delta == 0 || self.tf == 0 {
            return Err(Error::Corrupt("zero gap or frequency"));
        }
        self.id = self
            .id
            .checked_add(delta)
            .ok_or(Error::Corrupt("chunk id overflow"))?;
        self.list.df -= 1;
        Ok(())
    }
}
