//! Offline, single-file attachment collections. Each operation sees one committed
//! snapshot. Clone a [Library] to share it across threads. Search and capped
//! reads do not load a collection, a document or the full agent index.
//!
//! # Attach, search and read
//!
//! ```
//! use docmill_library::{Library, Read};
//!
//! # fn main() -> docmill_library::Result<()> {
//! let dir = std::env::temp_dir();
//! let path = dir.join(format!("example-topic-{}.dml", std::process::id()));
//! let library = Library::create(&path)?;
//! let bytes = "Pin,Idle current\nSENSE_EN,35µA\n".as_bytes();
//! let doc = library.add_bytes(bytes, "pins.csv", &Default::default())?;
//! let hits = library.search("35 uA", &Default::default())?;
//! let hit = &hits[0];
//! let part = library.read(hit.doc_id, Read::Chunk(hit.chunk_id), 2048)?;
//! assert!(part.text.contains("SENSE_EN"));
//! assert_eq!(library.raw(doc.id)?, bytes);
//! std::fs::remove_file(path)?;
//! # Ok(())
//! # }
//! ```
//!
//! Use [Library::open] for an existing file. Each add appends one transaction
//! and never converts the documents already stored. [AddOptions] defaults to
//! embedding originals. With a path reference, reading and searching still use
//! the cached conversion. Extraction verifies the source size and digest.
//! [Library::add_converted] stores a conversion made elsewhere, with or
//! without its original, and [Library::import] copies documents from another
//! collection, in both cases without converting anything.
//! [Library::remove] is logical and leaves prior bytes on disk.
//! See `FORMAT.md` in the crate for the wire format and its limits.
#![forbid(unsafe_code)]

mod chunk;
mod disk;
mod postings;
mod search;
mod snippet;
mod storage;
mod token;

use disk::Store;
pub use docmill::Progress;
pub use search::{Bm25, Hit, Retriever, SearchOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read as _, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// On-disk schema written to new files, independent of the converter and
/// agent index versions.
pub const FORMAT_VERSION: u32 = 2;
/// Oldest on-disk schema that can still be read and appended to.
pub const MIN_FORMAT_VERSION: u32 = 1;
/// Collection-local, monotonically allocated, never reused. Zero is invalid.
pub type DocId = u32;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("document {0} not found")]
    NotFound(DocId),
    #[error("invalid page, line range or item id")]
    Range,
    #[error("invalid argument: {0}")]
    Invalid(&'static str),
    #[error("unsupported library version {0}")]
    Version(u32),
    #[error("corrupt library: {0}")]
    Corrupt(&'static str),
    #[error("invalid library metadata: {0}")]
    Metadata(#[from] serde_json::Error),
    #[error("limit exceeded: {0}")]
    Limit(&'static str),
    #[error("referenced attachment no longer matches its size and SHA-256")]
    SourceChanged,
    /// The document was stored from its conversion alone. Use
    /// [Library::markdown] or [Library::read] instead.
    #[error("document {0} was stored without its original")]
    NoOriginal(DocId),
    #[error("add cancelled")]
    Cancelled,
    #[error(transparent)]
    Conversion(docmill::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl From<docmill::Error> for Error {
    fn from(e: docmill::Error) -> Self {
        match e {
            docmill::Error::Cancelled => Self::Cancelled,
            other => Self::Conversion(other),
        }
    }
}

/// The default embeds the attachment and never needs the source path again.
#[derive(Clone, Default)]
pub struct AddOptions {
    /// For a path only. Store an absolute path and verify it at extraction time.
    pub by_reference: bool,
    pub max_bytes: Option<usize>,
    pub max_pages: Option<usize>,
    /// Cancel cooperatively, including after the last page and before commit.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Called on the conversion thread with (completed pages, total pages).
    pub progress: Option<Progress>,
}

impl AddOptions {
    fn check(&self) -> Result<()> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Acquire))
        {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    fn check_size(&self, actual: u64) -> Result<()> {
        if let Some(max) = self.max_bytes
            && actual > max as u64
        {
            return Err(docmill::Error::TooLarge {
                limit: docmill::Limit::Bytes,
                maximum: max as u64,
                actual,
            }
            .into());
        }
        self.check()
    }
}

/// For byte inputs the display name must have a supported file extension.
#[derive(Debug, Clone, Copy)]
pub enum Source<'a> {
    Path(&'a Path),
    Bytes(&'a [u8]),
}

/// A document converted elsewhere, for [Library::add_converted]. The
/// Markdown and index must come from one export, normally
/// `docmill::convert_bytes` with [Library::conversion_options] followed by
/// `Document::markdown_with_index`. Other export options still work, but
/// placeholders, page markers and table layout then differ from [Library::add].
#[derive(Debug, Clone, Copy)]
pub struct Converted<'a> {
    /// Display name. Its extension gives the media type of the original.
    pub name: &'a str,
    pub markdown: &'a str,
    pub index: &'a docmill::AgentIndex,
    /// The exact bytes that were converted, checked against the index's
    /// SHA-256 and embedded. Without them [Library::raw] reports
    /// [Error::NoOriginal].
    pub original: Option<&'a [u8]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentInfo {
    pub id: DocId,
    pub name: String,
    pub media_type: String,
    /// Byte count of the original, zero when it is not stored.
    pub size: u64,
    /// SHA-256 of the original, also when it is not stored.
    pub sha256: String,
    pub reference: Option<PathBuf>,
    /// False when only the conversion was stored. Then [Library::raw] and
    /// [Library::materialize] fail with [Error::NoOriginal].
    #[serde(default = "stored")]
    pub has_original: bool,
    pub docmill_version: String,
    pub pages: usize,
    pub lines: usize,
    pub chunks: usize,
}

fn stored() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Table,
    Figure,
}

/// Pages, lines and chunk IDs start at one. Table and figure selectors use
/// agent-index IDs (e.g. "#/pictures/0") or their zero-based numeric suffix.
#[derive(Debug, Clone, Copy)]
pub enum Read<'a> {
    Page(usize),
    Lines(usize, usize),
    Table(&'a str),
    Figure(&'a str),
    Chunk(u32),
}

/// Coordinates describe the complete requested range, even when truncated.
/// A blank page has both line numbers set to zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passage {
    pub doc_id: DocId,
    pub page: usize,
    pub first_line: usize,
    pub last_line: usize,
    pub text: String,
    pub truncated: bool,
}

/// A path-based handle. Operations refresh from disk, including changes made
/// by other processes. The converter runs outside the commit lock.
#[derive(Debug, Clone)]
pub struct Library {
    path: PathBuf,
}

impl Library {
    /// Create a new empty collection. Never overwrite an existing file.
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        disk::create(path.as_ref())?;
        Self::open(path)
    }
    /// Open an existing collection. Read-only filesystem permissions suffice
    /// until add or remove is called.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().canonicalize()?;
        Store::open(&path, false)?;
        Ok(Self { path })
    }
    fn snapshot(&self) -> Result<Store> {
        Store::open(&self.path, false)
    }

    /// Add a path under its basename. The path's extension selects the parser.
    pub fn add_path(&self, path: impl AsRef<Path>, opts: &AddOptions) -> Result<DocumentInfo> {
        let path = path.as_ref();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Error::Invalid("expected a UTF-8 filename"))?;
        self.add(Source::Path(path), name, opts)
    }

    pub fn add_bytes(&self, bytes: &[u8], name: &str, opts: &AddOptions) -> Result<DocumentInfo> {
        self.add(Source::Bytes(bytes), name, opts)
    }

    /// Store the exact bytes used for conversion. Both sources use the same
    /// attachment-safe profile, without following local links in HTML/Markdown.
    pub fn add(&self, source: Source<'_>, name: &str, opts: &AddOptions) -> Result<DocumentInfo> {
        opts.check()?;
        check_name(name)?;
        let mut owned = Vec::new();
        let (bytes, hint, reference) = match source {
            Source::Bytes(_) if opts.by_reference => {
                return Err(Error::Invalid("references require a file path"));
            }
            Source::Bytes(b) => (b, Path::new(name), None),
            Source::Path(path) => {
                let reference = if opts.by_reference {
                    let canonical = path.canonicalize()?;
                    if canonical.to_str().is_none() {
                        return Err(Error::Invalid("reference path must be UTF-8"));
                    }
                    Some(canonical)
                } else {
                    None
                };
                let mut input = File::open(reference.as_deref().unwrap_or(path))?;
                let meta = input.metadata()?;
                if !meta.is_file() {
                    return Err(Error::Invalid("expected a regular file"));
                }
                opts.check_size(meta.len())?;
                let mut buf = [0; 32768];
                loop {
                    opts.check()?;
                    let n = input.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    opts.check_size(owned.len() as u64 + n as u64)?;
                    owned.extend_from_slice(&buf[..n]);
                }
                (owned.as_slice(), path, reference)
            }
        };
        opts.check_size(bytes.len() as u64)?;
        let options = docmill::Options {
            max_bytes: opts.max_bytes,
            max_pages: opts.max_pages,
            progress: opts.progress.clone(),
            cancel: opts.cancel.clone(),
            ..Self::conversion_options()
        };
        #[cfg(test)]
        tests::CONVERSIONS.with(|n| n.set(n.get() + 1));
        let doc = docmill::convert_bytes(bytes, hint, &options)?;
        opts.check()?;
        // convert_bytes contains decoder unwinds, but exporting the graph
        // is a separate public call. A malformed or very wide table must
        // not unwind across the embedding boundary or publish a partial add.
        let (md, index) =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| doc.markdown_with_index()))
                .map_err(|_| docmill::Error::Parse("could not export Markdown and index".into()))?;
        drop(doc);
        opts.check()?;
        let info = DocumentInfo {
            id: 0,
            name: name.to_owned(),
            media_type: media_type(hint)?.to_owned(),
            size: bytes.len() as u64,
            sha256: index.source.sha256.clone(),
            reference,
            has_original: true,
            docmill_version: env!("CARGO_PKG_VERSION").to_owned(),
            pages: index.counts.pages,
            lines: index.counts.lines,
            chunks: 0,
        };
        let (record, derived) = storage::Record::pack(info, &md, &index, opts)?;
        self.append(
            if opts.by_reference { &[] } else { bytes },
            &derived,
            record,
            opts,
        )
    }

    /// The conversion profile used by [Self::add], without limits, progress
    /// or cancellation. Use it to convert for [Self::add_converted].
    pub fn conversion_options() -> docmill::Options {
        docmill::Options {
            image_mode: docmill::ImageMode::Placeholder,
            page_markers: true,
            compact_tables: true,
            ..Default::default()
        }
    }

    /// Store a conversion made elsewhere without converting again. The index
    /// is checked against the Markdown. Of [AddOptions] only `cancel` and
    /// `max_bytes`, for the original, apply.
    pub fn add_converted(&self, doc: Converted<'_>, opts: &AddOptions) -> Result<DocumentInfo> {
        opts.check()?;
        check_name(doc.name)?;
        if opts.by_reference {
            return Err(Error::Invalid("references require a file path"));
        }
        let index = doc.index;
        check_index(doc.markdown, index)?;
        if let Some(bytes) = doc.original {
            opts.check_size(bytes.len() as u64)?;
            if hex_sha256(bytes) != index.source.sha256 {
                return Err(Error::Invalid(
                    "original does not match the SHA-256 in the index",
                ));
            }
        }
        let info = DocumentInfo {
            id: 0,
            name: doc.name.to_owned(),
            media_type: media_type(Path::new(doc.name))?.to_owned(),
            size: doc.original.map_or(0, |b| b.len() as u64),
            sha256: index.source.sha256.clone(),
            reference: None,
            has_original: doc.original.is_some(),
            docmill_version: env!("CARGO_PKG_VERSION").to_owned(),
            pages: index.counts.pages,
            lines: index.counts.lines,
            chunks: 0,
        };
        // The index is caller data. A mistake the checks above missed must
        // not unwind into the host or publish a partial record.
        let (record, derived) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            storage::Record::pack(info, doc.markdown, index, opts)
        }))
        .map_err(|_| Error::Invalid("index does not describe the Markdown"))??;
        self.append(doc.original.unwrap_or_default(), &derived, record, opts)
    }

    /// Copy every live document of another collection, in ID order, without
    /// converting. Each document is one transaction and gets a new ID here.
    /// Embedded originals are verified and copied, references stay
    /// references, and the stored conversion is copied byte for byte. A
    /// failure keeps the documents already imported. Of [AddOptions] only
    /// `cancel` and `max_bytes`, per original, apply.
    pub fn import(&self, from: &Library, opts: &AddOptions) -> Result<Vec<DocumentInfo>> {
        self.check_import(from)?;
        let source = from.snapshot()?;
        let mut ids = Vec::new();
        source.visit(|r| {
            ids.push(r.info.id);
            Ok(())
        })?;
        ids.into_iter()
            .map(|id| self.import_from(&source, id, opts))
            .collect()
    }

    /// Copy one document of another collection, as [Self::import] does.
    pub fn import_document(
        &self,
        from: &Library,
        id: DocId,
        opts: &AddOptions,
    ) -> Result<DocumentInfo> {
        self.check_import(from)?;
        self.import_from(&from.snapshot()?, id, opts)
    }

    fn check_import(&self, from: &Library) -> Result<()> {
        if from.path == self.path {
            return Err(Error::Invalid("cannot import a collection into itself"));
        }
        Ok(())
    }

    fn import_from(&self, source: &Store, id: DocId, opts: &AddOptions) -> Result<DocumentInfo> {
        opts.check()?;
        let (pos, record) = source.locate(id)?;
        let mut original = Vec::new();
        if record.info.has_original && record.info.reference.is_none() {
            opts.check_size(record.info.size)?;
            copy_original(source, &record, &mut original)?;
        }
        let mut derived = vec![0; disk::small((pos - record.base) as usize)? as usize];
        disk::at(&source.file, record.base, &mut derived)?;
        self.append(&original, &derived, record, opts)
    }

    fn append(
        &self,
        original: &[u8],
        derived: &[u8],
        mut record: storage::Record,
        opts: &AddOptions,
    ) -> Result<DocumentInfo> {
        opts.check()?;
        let mut store = Store::open(&self.path, true)?;
        store.add(original, derived, &mut record, opts)?;
        Ok(record.info)
    }

    /// Logical deletion. Previous commits remain in the file.
    pub fn remove(&self, id: DocId) -> Result<()> {
        Store::open(&self.path, true)?.remove(id)
    }

    pub fn info(&self, id: DocId) -> Result<DocumentInfo> {
        Ok(self.snapshot()?.get(id)?.info)
    }

    /// All live documents in ID order. For a single document use [Self::info].
    pub fn list(&self) -> Result<Vec<DocumentInfo>> {
        let store = self.snapshot()?;
        let mut out = Vec::new();
        store.visit(|r| {
            out.push(r.info);
            Ok(())
        })?;
        Ok(out)
    }

    /// Read at most 'cap' bytes, rounding down to a UTF-8 boundary.
    pub fn read(&self, id: DocId, selector: Read<'_>, cap: usize) -> Result<Passage> {
        let store = self.snapshot()?;
        store.get(id)?.view(&store.file).read(selector, cap)
    }

    /// Explicit opt-in to allocating the complete Markdown of one document.
    pub fn markdown(&self, id: DocId) -> Result<String> {
        let store = self.snapshot()?;
        let rec = store.get(id)?;
        storage::text(rec.markdown.all(rec.view(&store.file))?, false)
    }

    /// Return the complete docmill navigation index for the cached Markdown.
    pub fn index(&self, id: DocId) -> Result<docmill::AgentIndex> {
        let store = self.snapshot()?;
        let rec = store.get(id)?;
        Ok(serde_json::from_slice(
            &rec.index.all(rec.view(&store.file))?,
        )?)
    }

    /// Verify the original size and SHA-256 and return the complete bytes.
    /// A document stored without its original gives [Error::NoOriginal].
    pub fn raw(&self, id: DocId) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.copy(id, &mut bytes)?;
        Ok(bytes)
    }

    /// Stream to a new file, without overwriting a source, collection or other
    /// existing path. A failed integrity check removes the incomplete output.
    pub fn materialize(&self, id: DocId, path: impl AsRef<Path>) -> Result<PathBuf> {
        let path = path.as_ref();
        let mut file = disk::create_private(path)?;
        let result = self.copy(id, &mut file).and_then(|()| Ok(file.sync_all()?));
        drop(file);
        if let Err(e) = result {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        Ok(path.to_path_buf())
    }

    fn copy(&self, id: DocId, out: &mut impl Write) -> Result<()> {
        let store = self.snapshot()?;
        copy_original(&store, &store.get(id)?, out)
    }
}

fn copy_original(store: &Store, rec: &storage::Record, out: &mut impl Write) -> Result<()> {
    let info = &rec.info;
    if !info.has_original {
        return Err(Error::NoOriginal(info.id));
    }
    let mut file = if let Some(path) = &info.reference {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() != info.size {
            return Err(Error::SourceChanged);
        }
        file
    } else {
        let mut file = store.file.try_clone()?;
        file.seek(SeekFrom::Start(
            rec.base
                .checked_sub(info.size)
                .ok_or(Error::Corrupt("original offset"))?,
        ))?;
        file
    };
    let mut hasher = Sha256::new();
    let mut left = info.size;
    let mut buf = [0; 32768];
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..n])?;
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        left -= n as u64;
    }
    if hex(&hasher.finalize()) != info.sha256
        || (info.reference.is_some() && file.metadata()?.len() != info.size)
    {
        return Err(if info.reference.is_some() {
            Error::SourceChanged
        } else {
            Error::Corrupt("original SHA-256")
        });
    }
    Ok(())
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn check_name(name: &str) -> Result<()> {
    if name.trim().is_empty() || name.len() > 1024 || name.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "expected a nonempty name up to 1024 bytes without control characters",
        ));
    }
    Ok(())
}

// Every line number the chunker follows must exist in this Markdown.
fn check_index(md: &str, idx: &docmill::AgentIndex) -> Result<()> {
    let n = md.lines().count();
    let bad = |what| Err(Error::Invalid(what));
    if idx.version != docmill::INDEX_VERSION {
        return bad("unsupported agent index version");
    }
    let sha = &idx.source.sha256;
    if sha.len() != 64 || !sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return bad("index SHA-256 must be 64 lowercase hex digits");
    }
    if idx.counts.lines != n || idx.counts.pages != idx.pages.len() {
        return bad("index counts do not match the Markdown");
    }
    let range = |first: usize, last: usize| first >= 1 && first <= last && last <= n;
    if idx.pages.keys().any(|p| *p == 0)
        || idx
            .pages
            .values()
            .flatten()
            .any(|r| !range(r.first_line, r.last_line))
        || idx.headings.iter().any(|h| !range(h.line, h.line))
        || idx.tables.iter().any(|t| !range(t.first_line, t.last_line))
        || idx
            .figures
            .iter()
            .any(|f| !range(f.first_line, f.last_line))
    {
        return bad("index line range outside the Markdown");
    }
    Ok(())
}

fn media_type(path: &Path) -> Result<&'static str> {
    Ok(
        match path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "pdf" => "application/pdf",
            "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "html" | "htm" => "text/html",
            "md" | "markdown" => "text/markdown",
            "csv" => "text/csv",
            "tsv" => "text/tab-separated-values",
            _ => return Err(Error::Invalid("unsupported media type")),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// Conversions started on this thread, for tests that prove none ran.
        pub static CONVERSIONS: Cell<usize> = const { Cell::new(0) };
    }

    fn conversions() -> usize {
        CONVERSIONS.with(Cell::get)
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("docmill-lib-unit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn appending_and_importing_convert_only_the_new_input() {
        let dir = temp("count");
        let lib = Library::create(dir.join("chat.dml")).unwrap();
        let opts = AddOptions::default();
        let start = conversions();
        lib.add_bytes(b"Pin,Limit\nPORT_A,35uA\n", "a.csv", &opts)
            .unwrap();
        assert_eq!(conversions(), start + 1);
        let before = fs::read(&lib.path).unwrap();
        lib.add_bytes(b"# Second\n\nRESET_N is active low.\n", "b.md", &opts)
            .unwrap();
        // One more conversion, for the new input only, and the bytes of the
        // first document are untouched: the file grew by appending.
        assert_eq!(conversions(), start + 2);
        let after = fs::read(&lib.path).unwrap();
        assert_eq!(&after[..before.len()], before.as_slice());

        let doc =
            docmill::convert_bytes(b"Name\nVALUE_9\n", "c.csv", &Library::conversion_options())
                .unwrap();
        let (markdown, index) = doc.markdown_with_index();
        let n = conversions();
        lib.add_converted(
            Converted {
                name: "c.csv",
                markdown: &markdown,
                index: &index,
                original: None,
            },
            &opts,
        )
        .unwrap();
        let merged = Library::create(dir.join("merged.dml")).unwrap();
        assert_eq!(merged.import(&lib, &opts).unwrap().len(), 3);
        assert_eq!(conversions(), n);
        assert!(merged.search("VALUE_9", &Default::default()).unwrap().len() == 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
