use std::{
    fs,
    path::{Path, PathBuf},
};

/// Only originals, never captured Markdown or sidecar PNGs.
pub fn corpus() -> Vec<PathBuf> {
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if !path.to_string_lossy().ends_with(".docling_assets") {
                    visit(&path, out);
                }
            } else if !path.to_string_lossy().ends_with(".docling.md")
                && matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some(
                        "pdf"
                            | "docx"
                            | "xlsx"
                            | "pptx"
                            | "html"
                            | "htm"
                            | "csv"
                            | "tsv"
                            | "md"
                            | "markdown"
                    )
                )
            {
                out.push(path)
            }
        }
    }
    let root = std::env::var_os("DOCMILL_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../REFERENCE/corpus"))
        .join("docs");
    let mut out = vec![];
    if root.is_dir() {
        visit(&root, &mut out)
    }
    out.sort();
    out
}
