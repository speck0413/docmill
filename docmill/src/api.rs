//! Conversion boundary for embedding applications.
use super::{Document, ImageMode, MarkdownOptions, load};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Error returned by conversion and asset export.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("unsupported file extension {0:?}")]
    UnsupportedFormat(String),
    #[error("encrypted PDF (password required to unlock the file)")]
    EncryptedPdf,
    #[error("page {page}: cannot decode {unmapped} of {total} glyphs, check PDF font mappings")]
    UndecodablePage {
        page: usize,
        unmapped: usize,
        total: usize,
    },
    #[error("{limit:?} limit exceeded (maximum {maximum}, received {actual})")]
    TooLarge {
        limit: Limit,
        maximum: u64,
        actual: u64,
    },
    #[error("conversion cancelled")]
    Cancelled,
    #[error("cannot parse document: {0}")]
    Parse(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Bytes,
    Pages,
    /// Expanded positions in all tables, including implicit empty cells.
    TableCells,
    /// Internal guard on a decoded part or on padded table expansion.
    ExpandedBytes,
}

pub type Result<T> = std::result::Result<T, Error>;

/// Runs on the thread calling conversion. Arguments are pages completed
/// and total pages in this document.
pub type Progress = Arc<dyn Fn(usize, usize) + Send + Sync>;

/// Limits reject the whole input. Progress and cancellation state are
/// never retained by the resulting document.
#[derive(Default, Clone)]
pub struct Options {
    pub image_mode: ImageMode,
    pub page_markers: bool,
    pub compact_tables: bool,
    /// Omit extracted figure labels, as in the upstream Markdown exporter.
    pub strict_docling: bool,
    /// Separate small raised numeric runs from surrounding words in PDFs.
    pub docling_spacing: bool,
    /// When to recognize text in PDF pages and pictures (default auto).
    pub ocr: crate::OcrMode,
    /// Append presenter notes to their slide in PPTX documents (default off).
    pub speaker_notes: bool,
    /// PDF pages, slides, or worksheets. Other formats have one logical page.
    pub max_pages: Option<usize>,
    /// Maximum source file size, before decompression.
    pub max_bytes: Option<usize>,
    /// Set to true to stop at a page boundary.
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<Progress>,
}

impl Options {
    pub(crate) fn markdown(&self) -> MarkdownOptions {
        MarkdownOptions {
            page_markers: self.page_markers,
            compact_tables: self.compact_tables,
        }
    }
    pub(crate) fn check_cancelled(&self) -> Result<()> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
        {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    pub(crate) fn check(&self, limit: Limit, actual: u64) -> Result<()> {
        self.check_cancelled()?;
        let maximum = match limit {
            Limit::Bytes => self.max_bytes,
            Limit::Pages => self.max_pages,
            Limit::TableCells | Limit::ExpandedBytes => None,
        };
        if let Some(maximum) = maximum
            && actual > maximum as u64
        {
            return Err(Error::TooLarge {
                limit,
                maximum: maximum as u64,
                actual,
            });
        }
        Ok(())
    }
    /// Pages counted as done once reading is over; layout reports the rest.
    pub(crate) fn reading_share(total: usize) -> usize {
        total / 2
    }
    /// Report a PDF still being read, `fraction` (0 to 1) of the way through.
    pub(crate) fn reading(&self, fraction: f64, total: usize, last: &mut usize) -> Result<()> {
        let done = (fraction.clamp(0., 1.) * Self::reading_share(total) as f64) as usize;
        if done > *last {
            *last = done;
            self.completed(done, total)
        } else {
            self.check_cancelled()
        }
    }
    /// Report PDF layout: `done` of `total` pages, after reading's share.
    pub(crate) fn laid_out(&self, done: usize, total: usize) -> Result<()> {
        let share = Self::reading_share(total);
        self.completed(share + done * (total - share) / total.max(1), total)
    }
    pub(crate) fn completed(&self, done: usize, total: usize) -> Result<()> {
        self.check_cancelled()?;
        if let Some(cb) = &self.progress {
            cb(done, total);
            self.check_cancelled()?;
        }
        Ok(())
    }
}

/// Convert a file, resolving permitted local images relative to the input.
pub fn convert_path(path: impl AsRef<Path>, options: &Options) -> Result<Document> {
    options.check_cancelled()?;
    let path = path.as_ref();
    let file = File::open(path)?;
    options.check(Limit::Bytes, file.metadata()?.len())?;
    // A file may grow after metadata() or have an unknown size. Stop
    // reading at the first byte past the requested limit in either case.
    let limit = options
        .max_bytes
        .map_or(u64::MAX, |v| (v as u64).saturating_add(1));
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes)?;
    convert_source(&bytes, path, true, options)
}

/// Convert an attachment. Only the basename and its extension are used.
/// No path from the hint is opened and local image resolution is disabled.
pub fn convert_bytes(
    data: &[u8],
    file_name: impl AsRef<Path>,
    options: &Options,
) -> Result<Document> {
    convert_source(data, file_name.as_ref(), false, options)
}

fn convert_source(bytes: &[u8], path: &Path, local: bool, options: &Options) -> Result<Document> {
    options.check(Limit::Bytes, bytes.len() as u64)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    // Invalid documents can reach third-party decoders. Confine an unwind
    // to this request, even in a host that processes many attachments.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        load(&ext, bytes, path, local, options)
    }))
    .map_err(|_| Error::Parse("decoder panicked on invalid input".into()))?
    .map_err(|e| {
        e.downcast::<Error>()
            .unwrap_or_else(|err| Error::Parse(format!("{err:#}")))
    })
}

pub fn convert(path: impl AsRef<Path>) -> Result<Document> {
    convert_path(path, &Options::default())
}
pub fn convert_with_options(path: impl AsRef<Path>, options: Options) -> Result<Document> {
    convert_path(path, &options)
}
/// Legacy extension-only entry point. Prefer [convert_bytes] for named inputs.
pub fn parse(ext: &str, data: &[u8]) -> Result<Document> {
    parse_with_options(ext, data, Options::default())
}
pub fn parse_with_options(ext: &str, data: &[u8], options: Options) -> Result<Document> {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    convert_bytes(data, format!("document.{ext}"), &options)
}
