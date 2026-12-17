//! The page-level data Docling's stages pass along (docling/datamodel/base_models.py),
//! shaped so Docling's own JSON (pydantic model_dump_json) deserializes into it.

use super::geom::{BBox, TextCell};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A DocItemLabel value, as its string ("text", "section_header", ...).
pub type Label = String;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cluster {
    pub id: usize,
    pub label: Label,
    pub bbox: BBox,
    #[serde(default = "one")]
    pub confidence: f64,
    #[serde(default)]
    pub cells: Vec<TextCell>,
    #[serde(default)]
    pub children: Vec<Cluster>,
}

fn one() -> f64 {
    1.0
}

/// One table cell of TableStructurePrediction (docling_core TableCell).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TableCell {
    pub bbox: Option<BBox>,
    pub row_span: usize,
    pub col_span: usize,
    pub start_row_offset_idx: usize,
    pub end_row_offset_idx: usize,
    pub start_col_offset_idx: usize,
    pub end_col_offset_idx: usize,
    pub text: String,
    #[serde(default)]
    pub column_header: bool,
    #[serde(default)]
    pub row_header: bool,
    #[serde(default)]
    pub row_section: bool,
    #[serde(default)]
    pub fillable: bool,
}

/// base_models.Table: the table structure model's output for one table cluster.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Table {
    pub label: Label,
    pub id: usize,
    pub page_no: usize,
    pub cluster: Cluster,
    pub text: Option<String>,
    pub otsl_seq: Vec<String>,
    pub num_rows: usize,
    pub num_cols: usize,
    pub table_cells: Vec<TableCell>,
}

/// Everything the later stages know about one page (base_models.Page): size,
/// cells and geometry from the parser, then each stage's prediction.
pub struct PageState {
    /// 1-based, as Docling's page_no.
    pub page_no: usize,
    pub width: f64,
    pub height: f64,
    pub page: super::parse::Page,
    /// Page image at scale 2 (images_scale), for TableFormer and picture crops.
    pub image2: Option<image::RgbImage>,
    pub clusters: Vec<Cluster>,
    pub tables: BTreeMap<usize, Table>,
    pub scores: PageScores,
}

/// Per-page confidence (base_models.PageConfidenceScores); NaN where Docling leaves NaN.
#[derive(Clone, Copy, Debug)]
pub struct PageScores {
    pub parse_score: f64,
    pub layout_score: f64,
    pub table_score: f64,
    pub ocr_score: f64,
}

impl Default for PageScores {
    fn default() -> Self {
        PageScores { parse_score: f64::NAN, layout_score: f64::NAN, table_score: f64::NAN, ocr_score: f64::NAN }
    }
}
