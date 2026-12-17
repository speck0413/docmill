//! PageAssembleModel (docling/models/stages/page_assemble/page_assemble_model.py):
//! turns a page's post-processed clusters into page elements (text with its
//! sanitized text and hyperlink, tables, pictures, containers), in cluster order.
//! Form fields are off in docrag (no AcroForm extraction), so no element carries
//! a field item and containers are never field regions.

pub mod text;
pub mod url;

use super::geom::BBox;
use super::types::{Cluster, PageState, Table};
pub use url::Hyperlink;

/// TEXT_ELEM_LABELS in docling/models/base_layout_model.py.
pub const TEXT_ELEM_LABELS: [&str; 11] = [
    "text",
    "footnote",
    "caption",
    "checkbox_unselected",
    "checkbox_selected",
    "section_header",
    "page_header",
    "page_footer",
    "code",
    "list_item",
    "formula",
];
pub const PAGE_HEADER_LABELS: [&str; 2] = ["page_header", "page_footer"];
pub const TABLE_LABELS: [&str; 2] = ["table", "document_index"];
pub const FIGURE_LABEL: &str = "picture";
pub const CONTAINER_LABELS: [&str; 2] = ["form", "key_value_region"];

/// What kind of page element (the Python class) and what only that kind carries.
#[derive(Clone, Debug)]
pub enum Kind {
    /// TextElement: the sanitized text and the matched hyperlink.
    Text { text: String, hyperlink: Option<Hyperlink> },
    /// Table: TableFormer's prediction, or the empty fallback.
    Table(Table),
    /// FigureElement (no picture classification in docrag): text "".
    Figure,
    /// ContainerElement (form, key_value_region): text None.
    Container,
}

/// One assembled page element (base_models.PageElement and subclasses).
#[derive(Clone, Debug)]
pub struct Element {
    pub label: String,
    pub id: usize,
    pub page_no: usize,
    pub cluster: Cluster,
    pub kind: Kind,
}

impl Element {
    /// `element.text`: None for containers.
    pub fn text(&self) -> Option<&str> {
        match &self.kind {
            Kind::Text { text, .. } => Some(text),
            Kind::Table(t) => t.text.as_deref(),
            Kind::Figure => Some(""),
            Kind::Container => None,
        }
    }
    /// The Python class name, as recorded in the reference dumps.
    pub fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Text { .. } => "TextElement",
            Kind::Table(_) => "Table",
            Kind::Figure => "FigureElement",
            Kind::Container => "ContainerElement",
        }
    }
    pub fn hyperlink(&self) -> Option<&Hyperlink> {
        match &self.kind {
            Kind::Text { hyperlink, .. } => hyperlink.as_ref(),
            _ => None,
        }
    }
    /// `#/{page_no}/{cluster.id}`, the reading-order reference.
    pub fn element_ref(&self) -> String {
        format!("#/{}/{}", self.page_no, self.cluster.id)
    }
}

/// `_match_hyperlink`: the URI whose annotation rectangles cover the cluster
/// most (summed per URI, first maximum wins), if it covers at least half.
pub fn match_hyperlink(cluster_bbox: &BBox, page: &PageState) -> Option<Hyperlink> {
    let mut coverage: Vec<(String, f64)> = Vec::new();
    for hl in &page.page.hyperlinks {
        // docling-parse turns an empty URI into None, which Docling skips.
        if hl.uri.is_empty() {
            continue;
        }
        // PdfHyperlink.uri: AnyUrl when it parses, else the string.
        let uri = url::any_url(&hl.uri).unwrap_or_else(|| hl.uri.clone());
        let hl_bbox = hl.bbox.to_top_left_origin(page.height);
        let c = cluster_bbox.intersection_over_self(&hl_bbox);
        match coverage.iter_mut().find(|(u, _)| *u == uri) {
            Some(e) => e.1 += c,
            None => coverage.push((uri, 0.0 + c)),
        }
    }
    let mut best: Option<&(String, f64)> = None;
    for e in &coverage {
        if best.is_none_or(|b| e.1 > b.1) {
            best = Some(e);
        }
    }
    let (uri, cov) = best?;
    if *cov < 0.5 {
        return None;
    }
    Some(Hyperlink::parse(uri))
}

/// PageAssembleModel.__call__ for one page: the page's elements in cluster order.
pub fn assemble_page(page: &PageState) -> Vec<Element> {
    let mut elements = Vec::new();
    for cluster in &page.clusters {
        let label = cluster.label.as_str();
        let kind = if TEXT_ELEM_LABELS.contains(&label) {
            let text = text::sanitize_text(&text::cell_text_lines(&cluster.cells));
            let hyperlink = match_hyperlink(&cluster.bbox, page);
            Kind::Text { text, hyperlink }
        } else if TABLE_LABELS.contains(&label) {
            Kind::Table(page.tables.get(&cluster.id).cloned().unwrap_or_else(|| Table {
                label: cluster.label.clone(),
                id: cluster.id,
                page_no: page.page_no,
                cluster: cluster.clone(),
                text: Some(String::new()),
                otsl_seq: vec![],
                num_rows: 0,
                num_cols: 0,
                table_cells: vec![],
            }))
        } else if label == FIGURE_LABEL {
            Kind::Figure
        } else if CONTAINER_LABELS.contains(&label) {
            Kind::Container
        } else {
            continue;
        };
        elements.push(Element { label: cluster.label.clone(), id: cluster.id, page_no: page.page_no, cluster: cluster.clone(), kind });
    }
    elements
}
