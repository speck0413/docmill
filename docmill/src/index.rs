//! Stable Markdown navigation schema, version 1. See INDEX.md.
//! Line numbers are one-based and include both endpoints.
use crate::{Document, ImageMode, MarkdownOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const INDEX_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentIndex {
    pub version: u32,
    pub source: IndexSource,
    pub counts: IndexCounts,
    /// Blank or furniture-only pages have no line range.
    pub pages: BTreeMap<usize, Option<LineRange>>,
    pub headings: Vec<IndexHeading>,
    pub tables: Vec<IndexTable>,
    pub figures: Vec<IndexFigure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSource {
    pub file_name: String,
    /// Lowercase hex SHA-256 of the original input, before parsing.
    pub sha256: String,
}
impl IndexSource {
    /// Use when exporting an already loaded DoclingDocument.
    pub fn new(file_name: impl Into<String>, bytes: &[u8]) -> Self {
        Self {
            file_name: file_name.into(),
            sha256: Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexCounts {
    pub pages: usize,
    pub lines: usize,
    pub headings: usize,
    pub tables: usize,
    pub figures: usize,
    pub labels: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineRange {
    pub first_line: usize,
    pub last_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexHeading {
    pub level: usize,
    /// Emitted heading text including Markdown escapes, excluding the hashes and space.
    pub text: String,
    pub line: usize,
    pub page: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexTable {
    pub id: String,
    pub caption: Option<String>,
    pub pages: Vec<usize>,
    pub first_line: usize,
    pub last_line: usize,
    /// Cells of the actual Markdown header, without padding.
    pub header: Vec<String>,
    /// Body rows, excluding the header and separator.
    pub row_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexFigure {
    pub id: String,
    pub caption: Option<String>,
    pub page: usize,
    pub first_line: usize,
    pub last_line: usize,
    /// Unescaped text in reading order, including repeated labels.
    pub labels: Vec<String>,
    /// Geometric links into `labels`. A label index also identifies
    /// its TextItem child in the document, excluding the caption.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub associations: Vec<Association>,
}

/// A directed relation between native labels in one picture. Coordinates
/// are in whole points on the displayed page, from the upper left.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Association {
    pub kind: String,
    pub labels: Vec<usize>,
    /// Endpoints of a measured horizontal interval, in page x coordinates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<[i32; 2]>,
    /// Sampled centreline of the curve identified by a legend swatch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trace: Vec<[i32; 2]>,
}

impl Association {
    pub(crate) fn new(kind: &str, labels: impl Into<Vec<usize>>) -> Self {
        Self {
            kind: kind.to_owned(),
            labels: labels.into(),
            ..Self::default()
        }
    }
}

impl AgentIndex {
    pub(crate) fn new(source: IndexSource, numbers: impl Iterator<Item = usize>) -> Self {
        let mut pages: BTreeMap<_, _> = numbers.map(|n| (n, None)).collect();
        if pages.is_empty() {
            pages.insert(1, None);
        }
        Self {
            version: INDEX_VERSION,
            source,
            counts: IndexCounts::default(),
            pages,
            headings: Vec::new(),
            tables: Vec::new(),
            figures: Vec::new(),
        }
    }
    pub(crate) fn include(&mut self, page: usize, range: LineRange) {
        self.pages
            .entry(page)
            .or_default()
            .get_or_insert(range)
            .last_line = range.last_line;
    }
    pub(crate) fn finish(&mut self, md: &str) {
        self.counts = IndexCounts {
            pages: self.pages.len(),
            lines: md.lines().count(),
            headings: self.headings.len(),
            tables: self.tables.len(),
            figures: self.figures.len(),
            labels: self.figures.iter().map(|f| f.labels.len()).sum(),
        };
    }
    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).expect("index fields are JSON-compatible")
    }
}

impl Document {
    /// Navigation for the exact string returned by [Document::to_markdown].
    pub fn agent_index(&self) -> AgentIndex {
        self.markdown_with_index().1
    }
    /// Render the Markdown and its index with one traversal.
    pub fn markdown_with_index(&self) -> (String, AgentIndex) {
        self.export_indexed(self.image_mode, self.markdown_options)
    }
    pub fn export_indexed(
        &self,
        mode: ImageMode,
        options: MarkdownOptions,
    ) -> (String, AgentIndex) {
        self.model(mode)
            .export_indexed(mode, options, self.index_source())
    }
    pub(crate) fn index_source(&self) -> IndexSource {
        IndexSource {
            file_name: self.filename.clone(),
            sha256: self.sha256.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }
}
