//! Append-only transactions and a copy-on-write, 32-way document directory.
//! All offsets in this module are absolute. Only committed roots are traversed.
use crate::{DocId, Error, Result};
use std::{
    fs::{File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::Path,
};

const MAGIC: &[u8; 12] = b"DOCMILL-LIB\0";
const START: u64 = 16;
const PREFIX: u64 = 16;
const FOOTER: u64 = 16;
const FANOUT: usize = 32;
const NODE: usize = FANOUT * 8 + 4;
const META_LIMIT: usize = 64 * 1024;

pub fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}

fn u64le(b: &[u8]) -> u64 {
    u64::from_le_bytes(b[..8].try_into().unwrap())
}

pub fn small(n: usize) -> Result<u32> {
    n.try_into()
        .map_err(|_| Error::Limit("document section exceeds 4 GiB"))
}

pub fn at(file: &File, pos: u64, out: &mut [u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_exact_at(out, pos)?;
    }
    #[cfg(not(unix))]
    {
        use std::io::Read;
        // Each operation opens its own handle. The cursor is never shared.
        let mut handle = file;
        handle.seek(SeekFrom::Start(pos))?;
        handle.read_exact(out)?;
    }
    Ok(())
}

// Set permissions at creation, before attaching any conversation data.
pub fn create_private(path: &Path) -> Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

pub fn create(path: &Path) -> Result<()> {
    let mut file = create_private(path)?;
    file.lock()?;
    file.write_all(MAGIC)?;
    file.write_all(&crate::FORMAT_VERSION.to_le_bytes())?;
    file.sync_all()?;
    #[cfg(unix)]
    File::open(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?
    .sync_all()?;
    Ok(())
}

pub struct Store {
    pub file: File,
    end: u64,
    high: DocId,
    version: u32,
}

fn depth(high: DocId) -> u32 {
    high.saturating_sub(1).max(1).ilog2() / 5
}

fn checksum(start: u64, bytes: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(&start.to_le_bytes());
    h.update(bytes);
    h.finalize()
}

// Redundant backlink, independently checksummed. It is never sufficient
// for discovery: only an unbroken forward chain can publish a transaction.
fn footer(start: u64, end: u64) -> [u8; FOOTER as usize] {
    let mut bytes = [0; FOOTER as usize];
    bytes[..8].copy_from_slice(&start.to_le_bytes());
    bytes[8..12].copy_from_slice(&checksum(end, &start.to_le_bytes()).to_le_bytes());
    bytes[12..].copy_from_slice(b"CMIT");
    bytes
}

fn backlink(file: &File, lower: u64, end: u64) -> Result<bool> {
    let mut bytes = [0; FOOTER as usize];
    at(file, end - FOOTER, &mut bytes)?;
    let start = u64le(&bytes);
    Ok(start >= lower && start <= end - FOOTER && bytes == footer(start, end))
}

impl Store {
    pub fn open(path: &Path, write: bool) -> Result<Self> {
        let file = OpenOptions::new().read(true).write(write).open(path)?;
        if write {
            file.lock()?
        } else {
            file.lock_shared()?
        }
        let len = file.metadata()?.len();
        let mut header = [0; START as usize];
        if len < START {
            return Err(Error::Corrupt("short file header"));
        }
        at(&file, 0, &mut header)?;
        if &header[..12] != MAGIC {
            return Err(Error::Corrupt("wrong file signature"));
        }
        let version = u32le(&header[12..]);
        if !(crate::MIN_FORMAT_VERSION..=crate::FORMAT_VERSION).contains(&version) {
            return Err(Error::Version(version));
        }
        let mut end = START;
        let mut high = 0u32;
        // Never scan inside an attachment for a magic string. A transaction
        // can start only at the byte following a verified commit.
        while len - end >= PREFIX {
            let mut link = [0; PREFIX as usize];
            at(&file, end, &mut link)?;
            let next = u64le(&link);
            if checksum(end, &link[..12]) != u32le(&link[12..]) {
                // Do not turn interior damage into a destructive truncation.
                // A torn prefix has no published footer. Inspect the two
                // possible boundaries only as a veto, never for recovery.
                if backlink(&file, end, len)?
                    || (next >= end + PREFIX + FOOTER && next < len && backlink(&file, end, next)?)
                {
                    return Err(Error::Corrupt("broken link before a committed footer"));
                }
                break;
            }
            if next > len {
                break;
            }
            let id = u32le(&link[8..]);
            if next < end + PREFIX + NODE as u64 + FOOTER
                || id == 0
                || !(high..=high.saturating_add(1)).contains(&id)
            {
                return Err(Error::Corrupt("invalid transaction link"));
            }
            let mut found = [0; FOOTER as usize];
            at(&file, next - FOOTER, &mut found)?;
            if found != footer(end, next) {
                if next == len {
                    break;
                }
                return Err(Error::Corrupt("invalid interior commit"));
            }
            end = next;
            high = id;
        }
        // Each committed byte remains immutable. On systems with advisory
        // locks only snapshot selection needs a shared lock. Keeping it for
        // decompression or scoring can starve a writer under continuous reads.
        // Windows byte-range locks require the shared lock for the entire I/O.
        #[cfg(unix)]
        if !write {
            file.unlock()?;
        }
        Ok(Self {
            file,
            end,
            high,
            version,
        })
    }

    fn root(&self) -> u64 {
        if self.high == 0 {
            0
        } else {
            self.end - FOOTER - NODE as u64
        }
    }

    fn node(&self, pos: u64) -> Result<[u64; FANOUT]> {
        if pos == 0 {
            return Ok([0; FANOUT]);
        }
        if pos < START || pos > self.end.saturating_sub(NODE as u64) {
            return Err(Error::Corrupt("directory pointer"));
        }
        let mut bytes = [0; NODE];
        at(&self.file, pos, &mut bytes)?;
        if crc32fast::hash(&bytes[..NODE - 4]) != u32le(&bytes[NODE - 4..]) {
            return Err(Error::Corrupt("directory checksum"));
        }
        Ok(std::array::from_fn(|i| u64le(&bytes[i * 8..])))
    }

    pub fn get(&self, id: DocId) -> Result<crate::storage::Record> {
        Ok(self.locate(id)?.1)
    }

    /// The record and its absolute address. Document-local data occupies
    /// `[record.base, address)`.
    pub fn locate(&self, id: DocId) -> Result<(u64, crate::storage::Record)> {
        if id == 0 || id > self.high {
            return Err(Error::NotFound(id));
        }
        let mut pos = self.root();
        for level in (0..=depth(self.high)).rev() {
            pos = self.node(pos)?[((id - 1) >> (5 * level) & 31) as usize];
            if pos == 0 {
                return Err(Error::NotFound(id));
            }
        }
        Ok((pos, self.record(pos, id)?))
    }

    fn record(&self, pos: u64, id: DocId) -> Result<crate::storage::Record> {
        let mut head = [0u8; 8];
        at(&self.file, pos, &mut head)?;
        let len = u32le(&head) as usize;
        if len > META_LIMIT || pos + 8 + len as u64 > self.end {
            return Err(Error::Corrupt("record length"));
        }
        let mut bytes = vec![0; len];
        at(&self.file, pos + 8, &mut bytes)?;
        if crc32fast::hash(&bytes) != u32le(&head[4..]) {
            return Err(Error::Corrupt("record checksum"));
        }
        let r: crate::storage::Record = serde_json::from_slice(&bytes)?;
        if r.info.id != id || r.base > pos || r.base < START {
            return Err(Error::Corrupt("record address or id"));
        }
        if !r.info.has_original
            && (self.version < 2 || r.info.reference.is_some() || r.info.size != 0)
        {
            return Err(Error::Corrupt("document without original"));
        }
        Ok(r)
    }

    // No manifest or list of ids is materialized during a search.
    pub fn visit(&self, mut f: impl FnMut(crate::storage::Record) -> Result<()>) -> Result<()> {
        self.walk(self.root(), depth(self.high), 0, &mut f)
    }
    fn walk(
        &self,
        pos: u64,
        level: u32,
        prefix: u64,
        f: &mut impl FnMut(crate::storage::Record) -> Result<()>,
    ) -> Result<()> {
        for (i, child) in self.node(pos)?.into_iter().enumerate() {
            if child == 0 {
                continue;
            }
            let key = prefix | ((i as u64) << (5 * level));
            if key >= self.high as u64 {
                return Err(Error::Corrupt("directory id"));
            }
            if level == 0 {
                f(self.record(child, key as DocId + 1)?)?
            } else {
                self.walk(child, level - 1, key, f)?
            }
        }
        Ok(())
    }

    pub fn next_id(&self) -> Result<DocId> {
        self.high
            .checked_add(1)
            .ok_or(Error::Limit("document ids exhausted"))
    }

    pub fn add(
        &mut self,
        original: &[u8],
        derived: &[u8],
        record: &mut crate::storage::Record,
        opts: &crate::AddOptions,
    ) -> Result<()> {
        let id = self.next_id()?;
        record.info.id = id;
        record.base = self.end + PREFIX + original.len() as u64;
        let meta = serde_json::to_vec(record)?;
        if meta.len() > META_LIMIT {
            return Err(Error::Limit("document metadata too large"));
        }
        if !record.info.has_original {
            self.upgrade()?;
        }
        self.begin()?;
        for block in original.chunks(1 << 20).chain(derived.chunks(1 << 20)) {
            opts.check()?;
            self.file.write_all(block)?;
        }
        let pos = self.file.stream_position()?;
        self.file.write_all(&small(meta.len())?.to_le_bytes())?;
        self.file.write_all(&crc32fast::hash(&meta).to_le_bytes())?;
        self.file.write_all(&meta)?;
        self.commit(id, pos, opts)
    }

    pub fn remove(&mut self, id: DocId) -> Result<()> {
        self.get(id)?;
        self.begin()?;
        self.commit(id, 0, &Default::default())
    }

    // Version 1 cannot describe a document without its original. Only the
    // low byte of the version changes, from 1 to 2, so a torn write is
    // impossible. Both values describe every committed transaction, so a
    // crash after this sync leaves a valid version 2 file.
    fn upgrade(&mut self) -> Result<()> {
        if self.version >= 2 {
            return Ok(());
        }
        self.file.seek(SeekFrom::Start(12))?;
        self.file.write_all(&[2])?;
        self.file.sync_all()?;
        self.version = 2;
        Ok(())
    }

    fn begin(&mut self) -> Result<()> {
        if self.file.metadata()?.len() != self.end {
            // Persist removal of an incomplete tail before reusing its bytes.
            self.file.set_len(self.end)?;
            self.file.sync_all()?;
        }
        self.file.seek(SeekFrom::Start(self.end))?;
        self.file.write_all(&[0; PREFIX as usize])?;
        Ok(())
    }

    fn commit(&mut self, id: DocId, entry: u64, options: &crate::AddOptions) -> Result<()> {
        let high = self.high.max(id);
        let mut nodes = Vec::new();
        let mut pos = self.root();
        for level in (0..=depth(high)).rev() {
            let mut pointers = if level > depth(self.high) {
                let mut root = [0; FANOUT];
                root[0] = pos;
                root
            } else {
                self.node(pos)?
            };
            let slot = (((id - 1) >> (level * 5)) & 31) as usize;
            pos = pointers[slot];
            pointers[slot] = 0;
            nodes.push((slot, pointers));
        }
        // Old readers can still follow the old root. Only the path to this
        // document is copied, with a new root always written last.
        let mut child = entry;
        self.file.seek(SeekFrom::End(0))?;
        for (slot, mut node) in nodes.into_iter().rev() {
            node[slot] = child;
            child = self.file.stream_position()?;
            let mut buf = [0; NODE];
            for (dst, addr) in buf.as_chunks_mut::<8>().0.iter_mut().zip(node) {
                dst.copy_from_slice(&addr.to_le_bytes())
            }
            let crc = crc32fast::hash(&buf[..NODE - 4]);
            buf[NODE - 4..].copy_from_slice(&crc.to_le_bytes());
            self.file.write_all(&buf)?;
        }
        let end = self.file.stream_position()? + FOOTER;
        let mut link = [0; PREFIX as usize];
        link[..8].copy_from_slice(&end.to_le_bytes());
        link[8..12].copy_from_slice(&high.to_le_bytes());
        let crc = checksum(self.end, &link[..12]);
        link[12..].copy_from_slice(&crc.to_le_bytes());
        self.file.seek(SeekFrom::Start(self.end))?;
        self.file.write_all(&link)?;
        self.file.sync_all()?;
        options.check()?;
        self.file.seek(SeekFrom::Start(end - FOOTER))?;
        self.file.write_all(&footer(self.end, end))?;
        self.file.sync_all()?;
        Ok(())
    }
}
