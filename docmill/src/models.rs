//! Where the model files are. A program sets the four paths with
//! [`set_model_paths`]; a path left unset falls back to the default layout
//! under `$DOCMILL_MODELS` and, in the full build, to the embedded copy.
//! A missing model is looked for again at the next conversion, so files
//! that arrive later are used without a restart. A model, or a failure to
//! load one, is kept until its path, size or modification time changes.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// The model files of each role. `None` means the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelPaths {
    /// PP-OCR text detection (ONNX).
    pub ocr_detection: Option<PathBuf>,
    /// PP-OCR text recognition (ONNX, alphabet in the `character` metadata).
    pub ocr_recognition: Option<PathBuf>,
    /// Docling layout model, RT-DETRv2 (`model.safetensors` of docling-layout-heron).
    pub layout: Option<PathBuf>,
    /// TableFormer table structure (safetensors, fast or accurate).
    pub table: Option<PathBuf>,
}

/// A model role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    OcrDetection,
    OcrRecognition,
    Layout,
    Table,
}

impl Role {
    /// The file's place under `$DOCMILL_MODELS`.
    pub const fn default_path(self) -> &'static str {
        match self {
            Role::OcrDetection => "ppocr/PP-OCRv6_det_small.onnx",
            Role::OcrRecognition => "ppocr/PP-OCRv6_rec_small.onnx",
            Role::Layout => "heron/model.safetensors",
            Role::Table => "tableformer/fast/tableformer_fast.safetensors",
        }
    }
}

/// Whether this build has the layout and table recognition code (feature
/// `ml` or `full`). Without it the layout and table paths are ignored.
pub const LEARNED_LAYOUT: bool = cfg!(feature = "ml");

static PATHS: RwLock<Option<ModelPaths>> = RwLock::new(None);

/// Use these model files from the next conversion on. Models already loaded
/// from other paths are dropped once no conversion uses them.
pub fn set_model_paths(paths: ModelPaths) {
    *PATHS.write().unwrap_or_else(|e| e.into_inner()) = Some(paths);
}

/// The file a role uses now: the set path, else the default layout under
/// `$DOCMILL_MODELS`. `None` when neither names one (the full build then
/// uses its embedded copy).
pub fn model_path(role: Role) -> Option<PathBuf> {
    resolve(
        PATHS.read().unwrap_or_else(|e| e.into_inner()).as_ref(),
        role,
    )
}

fn resolve(set: Option<&ModelPaths>, role: Role) -> Option<PathBuf> {
    let chosen = set.and_then(|p| match role {
        Role::OcrDetection => p.ocr_detection.clone(),
        Role::OcrRecognition => p.ocr_recognition.clone(),
        Role::Layout => p.layout.clone(),
        Role::Table => p.table.clone(),
    });
    chosen.or_else(|| {
        std::env::var_os("DOCMILL_MODELS")
            .filter(|d| !d.is_empty())
            .map(|d| Path::new(&d).join(role.default_path()))
    })
}

/// Where a model's bytes come from: a file (with its size and modification
/// time, so a changed file is loaded again) or the embedded copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    File(PathBuf, u64, Option<std::time::SystemTime>),
    #[cfg_attr(not(feature = "full"), allow(dead_code))]
    Embedded,
}

impl Source {
    pub(crate) fn read(
        &self,
        what: &str,
        embedded: Option<&'static [u8]>,
    ) -> Result<Vec<u8>, String> {
        match self {
            Source::File(p, ..) => {
                std::fs::read(p).map_err(|e| format!("{what} model {}: {e}", p.display()))
            }
            Source::Embedded => embedded
                .map(<[u8]>::to_vec)
                .ok_or_else(|| format!("{what} model is not embedded")),
        }
    }
}

/// The source of a role: its file when one is named and present, the
/// embedded copy in the full build, else why there is none.
pub(crate) fn source(role: Role, what: &str) -> Result<Source, String> {
    source_at(model_path(role), what)
}

fn source_at(path: Option<PathBuf>, what: &str) -> Result<Source, String> {
    match path {
        Some(p) => match std::fs::metadata(&p) {
            Ok(m) if m.is_file() => {
                let modified = m.modified().ok();
                Ok(Source::File(p, m.len(), modified))
            }
            _ if cfg!(feature = "full") => Ok(Source::Embedded),
            _ => Err(format!("no {what} model ({} is missing)", p.display())),
        },
        None if cfg!(feature = "full") => Ok(Source::Embedded),
        None => Err(format!(
            "no {what} model (set DOCMILL_MODELS or use the full build)"
        )),
    }
}

/// One loaded model (or the reason it failed) per key, loaded again when
/// the key changes.
pub(crate) struct Cache<K, M> {
    slot: Mutex<Option<(K, Loaded<M>)>>,
}

type Loaded<M> = Result<Arc<M>, String>;

impl<K: PartialEq + Clone, M> Cache<K, M> {
    pub(crate) const fn new() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }

    pub(crate) fn get(
        &self,
        key: K,
        load: impl FnOnce(&K) -> Result<M, String>,
    ) -> Result<Arc<M>, String> {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, m)) = slot.as_ref()
            && *k == key
        {
            return m.clone();
        }
        let m = load(&key).map(Arc::new);
        *slot = Some((key, m.clone()));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_loads_again_only_when_its_file_changes() {
        let cache: Cache<u8, u8> = Cache::new();
        assert!(cache.get(1, |_| Err("bad file".into())).is_err());
        // The same file is not read again.
        assert!(cache.get(1, |_| Ok(7)).is_err());
        // A changed file (new key) loads, and stays loaded.
        assert_eq!(*cache.get(2, |_| Ok(7)).unwrap(), 7);
        assert_eq!(*cache.get(2, |_| Ok(8)).unwrap(), 7);
    }

    #[test]
    fn a_file_that_arrives_later_is_found() {
        let dir = std::env::temp_dir().join(format!("docmill-models-{}", std::process::id()));
        let file = dir.join("det.onnx");
        let _ = std::fs::remove_dir_all(&dir);
        let missing = source_at(Some(file.clone()), "OCR detection");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&file, b"x").unwrap();
        let found = source_at(Some(file.clone()), "OCR detection");
        let _ = std::fs::remove_dir_all(&dir);
        if !cfg!(feature = "full") {
            assert!(missing.unwrap_err().contains("is missing"));
        }
        assert!(matches!(found, Ok(Source::File(p, 1, _)) if p == file));
    }

    #[test]
    fn a_set_path_wins_over_the_folder() {
        let set = ModelPaths {
            layout: Some(PathBuf::from("custom/layout.safetensors")),
            ..Default::default()
        };
        assert_eq!(
            resolve(Some(&set), Role::Layout),
            Some(PathBuf::from("custom/layout.safetensors"))
        );
    }
}
