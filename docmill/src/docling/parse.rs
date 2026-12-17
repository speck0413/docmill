//! docling-parse through native/docling_parse_shim.cpp: the same decoder and
//! Blend2D renderer as Docling's ThreadedDoclingParseDocumentBackend.

use super::geom::{BBox, Origin, Rect, TextCell};
use std::ffi::{CStr, CString, c_char, c_int, c_uchar, c_void};
use std::path::Path;
use std::sync::Once;

unsafe extern "C" {
    fn dp_free(p: *mut c_void);
    fn dp_init(resources: *const c_char);
    fn dp_open(path: *const c_char, err: *mut *mut c_char) -> *mut c_void;
    fn dp_page_count(doc: *mut c_void) -> c_int;
    fn dp_close(doc: *mut c_void);
    fn dp_page_open(doc: *mut c_void, index: c_int, err: *mut *mut c_char) -> *mut c_void;
    fn dp_page_close(page: *mut c_void);
    fn dp_page_json(page: *mut c_void) -> *mut c_char;
    fn dp_render(page: *mut c_void, scale: f64, shared: c_int, w: *mut c_int, h: *mut c_int) -> *mut c_uchar;
}

static INIT: Once = Once::new();

unsafe fn take_string(p: *mut c_char) -> String {
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { dp_free(p as *mut c_void) };
    s
}

/// docling-parse's resources (CMaps, standard fonts, glyph lists): $DOCMILL_DOCLING_RESOURCES,
/// else `docling-parse-resources` beside the executable.
fn resources_dir() -> anyhow::Result<std::path::PathBuf> {
    if let Some(dir) = std::env::var_os("DOCMILL_DOCLING_RESOURCES") {
        return Ok(dir.into());
    }
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap_or(Path::new(".")).join("docling-parse-resources");
    if dir.is_dir() {
        return Ok(dir);
    }
    anyhow::bail!(
        "docling-parse resources not found. Set DOCMILL_DOCLING_RESOURCES or place docling-parse-resources beside docmill."
    )
}

pub struct Doc {
    ptr: *mut c_void,
}
unsafe impl Send for Doc {}
unsafe impl Sync for Doc {}

impl Doc {
    pub fn open(path: &Path) -> anyhow::Result<Doc> {
        let res = resources_dir()?;
        INIT.call_once(|| {
            let c = CString::new(res.to_string_lossy().as_bytes()).unwrap();
            unsafe { dp_init(c.as_ptr()) };
        });
        let c = CString::new(path.to_string_lossy().as_bytes())?;
        let mut err: *mut c_char = std::ptr::null_mut();
        let ptr = unsafe { dp_open(c.as_ptr(), &mut err) };
        if ptr.is_null() {
            let msg = if err.is_null() { String::new() } else { unsafe { take_string(err) } };
            anyhow::bail!("docling-parse could not load {}: {msg}", path.display());
        }
        Ok(Doc { ptr })
    }
    pub fn page_count(&self) -> usize {
        unsafe { dp_page_count(self.ptr) }.max(0) as usize
    }
    /// Decode page `index` (0-based).
    pub fn page(&self, index: usize) -> anyhow::Result<Page> {
        let mut err: *mut c_char = std::ptr::null_mut();
        let ptr = unsafe { dp_page_open(self.ptr, index as c_int, &mut err) };
        if ptr.is_null() {
            let msg = if err.is_null() { String::new() } else { unsafe { take_string(err) } };
            anyhow::bail!("{msg}");
        }
        let json = unsafe { take_string(dp_page_json(ptr)) };
        let raw: RawPage = serde_json::from_str(&json)?;
        Ok(Page::new(ptr, raw))
    }
}

impl Drop for Doc {
    fn drop(&mut self) {
        unsafe { dp_close(self.ptr) }
    }
}

#[derive(serde::Deserialize)]
struct RawCell {
    r: [f64; 8],
    text: String,
    font_key: String,
    font_name: String,
    #[allow(dead_code)]
    widget: bool,
    ltr: bool,
    rendering_mode: i32,
    visibility: String,
}

#[derive(serde::Deserialize)]
struct RawLink {
    bbox: [f64; 4],
    uri: String,
}

#[derive(serde::Deserialize)]
struct RawPage {
    #[allow(dead_code)]
    angle: i32,
    crop_bbox: [f64; 4],
    #[allow(dead_code)]
    media_bbox: [f64; 4],
    words: Vec<RawCell>,
    lines: Vec<RawCell>,
    hyperlinks: Vec<RawLink>,
    shape_lines: Vec<[f64; 4]>,
    shape_boxes: Vec<[f64; 4]>,
}

pub struct Hyperlink {
    /// Bottom-left origin, as docling-parse gives it.
    pub bbox: BBox,
    pub uri: String,
}

/// One decoded page: what Docling's backend exposes, with cells already in
/// top-left coordinates as ThreadedDoclingParsePageBackend.get_segmented_page leaves them.
pub struct Page {
    ptr: *mut c_void,
    pub width: f64,
    pub height: f64,
    pub lines: Vec<TextCell>,
    pub words: Vec<TextCell>,
    pub hyperlinks: Vec<Hyperlink>,
    /// get_shape_lines() and get_connected_shape_bounding_boxes(), top-left origin.
    pub shape_lines: Vec<BBox>,
    pub shape_boxes: Vec<BBox>,
}
unsafe impl Send for Page {}

fn cells(raw: Vec<RawCell>, page_height: f64) -> Vec<TextCell> {
    raw.into_iter()
        .enumerate()
        .map(|(index, c)| {
            let rect = Rect {
                r_x0: c.r[0],
                r_y0: c.r[1],
                r_x1: c.r[2],
                r_y1: c.r[3],
                r_x2: c.r[4],
                r_y2: c.r[5],
                r_x3: c.r[6],
                r_y3: c.r[7],
                coord_origin: Origin::BottomLeft,
            };
            // docling-parse emits U+0000 for unmapped glyphs; Docling shows U+FFFD.
            let text = c.text.replace('\u{0}', "\u{FFFD}");
            TextCell {
                index,
                rect: rect.to_top_left_origin(page_height),
                orig: text.clone(),
                text,
                from_ocr: false,
                confidence: 1.0,
                font_name: c.font_name,
                font_key: c.font_key,
                left_to_right: c.ltr,
                rendering_mode: c.rendering_mode,
                visibility: c.visibility,
            }
        })
        .collect()
}

impl Page {
    fn new(ptr: *mut c_void, raw: RawPage) -> Page {
        let [x0, y0, x1, y1] = raw.crop_bbox;
        let width = (x1 - x0).abs();
        // PdfPageGeometry.height: sqrt((r_x3 - r_x0)^2 + (r_y3 - r_y0)^2), i.e. |y1 - y0|.
        let height = (y1 - y0).abs();
        let tl = |b: &[f64; 4]| BBox::bl(b[0], b[1], b[2], b[3]).to_top_left_origin(height);
        Page {
            ptr,
            width,
            height,
            lines: cells(raw.lines, height),
            words: cells(raw.words, height),
            hyperlinks: raw
                .hyperlinks
                .into_iter()
                .map(|h| Hyperlink { bbox: BBox::bl(h.bbox[0], h.bbox[1], h.bbox[2], h.bbox[3]), uri: h.uri })
                .collect(),
            shape_lines: raw.shape_lines.iter().map(tl).collect(),
            shape_boxes: raw.shape_boxes.iter().map(tl).collect(),
        }
    }

    /// The page as RGB, the way Docling's page.get_image(scale) returns it: scale 1.0 from the
    /// threaded renderer's pass, any other scale from a fresh render (RGBA with alpha dropped).
    pub fn render(&self, scale: f64) -> anyhow::Result<image::RgbImage> {
        let (mut w, mut h) = (0, 0);
        let shared = if scale == 1.0 { 1 } else { 0 };
        let p = unsafe { dp_render(self.ptr, scale, shared, &mut w, &mut h) };
        if p.is_null() {
            anyhow::bail!("docling-parse rendered an empty page");
        }
        let n = (w as usize) * (h as usize);
        let rgba = unsafe { std::slice::from_raw_parts(p, n * 4) };
        let mut rgb = Vec::with_capacity(n * 3);
        for px in rgba.as_chunks::<4>().0 {
            rgb.extend_from_slice(&px[..3]);
        }
        unsafe { dp_free(p as *mut c_void) };
        Ok(image::RgbImage::from_raw(w as u32, h as u32, rgb).expect("canvas size"))
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        unsafe { dp_page_close(self.ptr) }
    }
}
