//! Docling's standard PDF pipeline (docling 2.157, docling-ibm-models 4.0.5,
//! docling-parse 7.29), as docrag configures it: no OCR, TableFormer accurate,
//! picture images at scale 2. Every stage but the two networks is a port of the
//! Python code with the same arithmetic, so the output matches Docling's
//! DoclingDocument; the networks run in ONNX Runtime from the same weights.
// The ports keep the loops and branches of the Python and C++ they follow, line for line, so they can be
// checked against it; these lints would reshape them.
#![allow(
    clippy::needless_range_loop,
    clippy::collapsible_if,
    clippy::manual_is_multiple_of,
    clippy::needless_question_mark,
    clippy::question_mark,
    clippy::too_many_arguments
)]

pub mod assemble;
pub mod confidence;
pub mod document;
pub mod geom;
pub mod layout;
pub mod numpy;
pub mod parse;
pub mod pipeline;
pub mod postprocess;
pub mod raised;
pub mod reading_order;
pub mod table;
pub mod types;

/// The process-wide ONNX Runtime environment both models share.
pub fn ort_environment() -> anyhow::Result<ort::environment::Environment> {
    static ENV: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    if let Some(env) = ENV.get() {
        return Ok(env.clone());
    }
    let env = ort::init().with_name("docmill").build().map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(ENV.get_or_init(|| env).clone())
}
