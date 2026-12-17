//! StandardPdfPipeline as docrag configures it: docling-parse cells and renders,
//! heron layout, layout post-processing, TableFormer accurate with cell matching,
//! page assembly, reading order and the DoclingDocument, plus the confidence report.

use super::confidence;
use super::document::{self, DoclingDocument};
use super::layout::LayoutModel;
use super::parse::Doc;
use super::postprocess::{layout_score, postprocess};
use super::table::TableModel;
use super::types::{Cluster, PageScores, PageState};
use std::path::{Path, PathBuf};

/// The models, found in one folder: `heron.onnx` and `tableformer/` (encoder.onnx,
/// decoder.onnx, bbox.onnx, tm_config.json), with `docling-parse-resources/` there or
/// beside the executable. The folder is $DOCMILL_DOCLING_MODELS, else `docling-models`
/// beside the executable.
pub struct Models {
    layout: LayoutModel,
    tables: TableModel,
    join_raised: bool,
}

pub fn models_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DOCMILL_DOCLING_MODELS") {
        return Ok(PathBuf::from(dir));
    }
    let exe = std::env::current_exe()?;
    Ok(exe.parent().unwrap_or(Path::new(".")).join("docling-models"))
}

impl Models {
    /// Docling runs its models with num_threads = 4 in docrag. `join_raised` turns on
    /// docmill's approved deviation (`super::raised`); off reproduces Docling's text.
    pub fn load(dir: &Path, threads: usize, join_raised: bool) -> anyhow::Result<Models> {
        let missing = |p: &Path| -> anyhow::Result<()> {
            anyhow::ensure!(
                p.exists(),
                "{} is missing. Put docmill's Docling models in docling-models beside docmill, or set DOCMILL_DOCLING_MODELS to their folder.",
                p.display()
            );
            Ok(())
        };
        missing(&dir.join("heron.onnx"))?;
        missing(&dir.join("tableformer"))?;
        // docling-parse's resources: in this folder, else where `parse` looks for them
        // ($DOCMILL_DOCLING_RESOURCES, or docling-parse-resources beside docmill).
        let resources = dir.join("docling-parse-resources");
        if resources.is_dir() && std::env::var_os("DOCMILL_DOCLING_RESOURCES").is_none() {
            // SAFETY: set once, before docling-parse is initialised and before any thread reads it.
            unsafe { std::env::set_var("DOCMILL_DOCLING_RESOURCES", resources) };
        }
        let mut tables = TableModel::load(&dir.join("tableformer"), threads)?;
        tables.join_raised = join_raised;
        Ok(Models { layout: LayoutModel::load(&dir.join("heron.onnx"), threads)?, tables, join_raised })
    }
}

pub struct Conversion {
    pub document: DoclingDocument,
    /// ConfidenceReport as Docling serializes it.
    pub confidence: serde_json::Value,
}

fn has_picture(clusters: &[Cluster]) -> bool {
    clusters.iter().any(|c| c.label == "picture" || has_picture(&c.children))
}

/// Convert one PDF the way docrag's Docling does.
pub fn convert_pdf(path: &Path, models: &Models) -> anyhow::Result<Conversion> {
    let bytes = std::fs::read(path)?;
    let doc = Doc::open(path)?;
    let mut pages = Vec::with_capacity(doc.page_count());
    for index in 0..doc.page_count() {
        let mut page = doc.page(index)?;
        let (width, height) = (page.width, page.height);
        let mut scores = PageScores {
            parse_score: confidence::parse_score(page.lines.iter().map(|c| c.text.as_str())),
            ..Default::default()
        };
        if models.join_raised {
            super::raised::join_lines(&mut page);
        }
        let image1 = page.render(1.0)?;
        let image2 = page.render(2.0)?;
        let raw = models.layout.predict(&image1, width, height)?;
        drop(image1);
        let mut clusters = postprocess(raw, &page.lines, width, height);
        scores.layout_score = layout_score(&clusters);
        let tables = models.tables.predict(&page, &image2, &mut clusters, index + 1)?;
        // The scale-2 image is only needed again for picture crops.
        let image2 = has_picture(&clusters).then_some(image2);
        pages.push(PageState { page_no: index + 1, width, height, page, image2, clusters, tables, scores });
    }
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let document = document::build_document(&pages, name, document::binary_hash(&bytes), &[]);
    let scores: Vec<(usize, PageScores)> = pages.iter().map(|p| (p.page_no, p.scores)).collect();
    Ok(Conversion { document, confidence: confidence::report(&scores) })
}
