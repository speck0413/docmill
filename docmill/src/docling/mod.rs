//! Docling's standard PDF pipeline (docling 2.157, docling-ibm-models 4.0.5,
//! docling-parse 7.29), as docrag configures it: no OCR, TableFormer accurate,
//! picture images at scale 2. Every stage but the two networks is a port of the
//! Python code with the same arithmetic, so the output matches Docling's
//! DoclingDocument; the networks run in ONNX Runtime from the same weights.

pub mod assemble;
pub mod document;
pub mod geom;
pub mod layout;
pub mod parse;
pub mod postprocess;
pub mod reading_order;
pub mod table;
pub mod types;
