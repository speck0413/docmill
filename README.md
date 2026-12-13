# docmill

A Rust library and CLI for converting local attachments to Markdown, JSON, text and PNG
assets offline. The default PDF pipeline uses geometric layout heuristics.
The optional full build adds neural layout and table recognition. See [the design](PLAN.md), [measurements](EVAL.md),
[dependencies](DEPENDENCIES.md) and [attribution](NOTICE).

## Use

Build from the locked offline cache with `cargo build --release --offline --locked`.
Replace `docling FILE` with `docmill convert FILE`. The CLI accepts one local
source and one output format per invocation. Use `docmill convert --help`
to list the options and `docmill --version` to check the release.

```sh
target/release/docmill convert input.pdf --to md --index --image-export-mode placeholder -o converted
target/release/docmill convert input.pdf --to json --image-export-mode referenced -o converted
target/release/docmill convert input.pdf --to text -o converted
```

| Option | Result |
|---|---|
| `--to md` (default) | `input.md` |
| `--to json` | `input.json`, DoclingDocument 1.13.0 |
| `--to text` | `input.txt`, plain text with lists and pipe tables |
| `--image-export-mode embedded` (CLI default) | Data URIs in Markdown or JSON |
| `--image-export-mode referenced` | `input_artifacts/image_000000_<sha256>.png` and subsequent files |
| `--image-export-mode placeholder` | `<!-- image -->` in Markdown, picture nodes without image data in JSON |
| `--index` | Write `input.index.json` beside Markdown with exact [line ranges and metadata](INDEX.md). |
| `--strict-docling` | Omit the additional PDF figure labels from Markdown, plain text, JSON and the index. |
| `-o DIR` or `--output DIR` | Destination directory, current directory by default |

For smaller retrieval payloads, use `--to md --image-export-mode placeholder
--compact-tables`. This applies Docling's compact table convention, removing
alignment padding without rewriting values. Add `--page-markers` for
`<!-- page: N -->` at transitions between pages with provenance. Both flags
are Markdown-only and off by default. The equivalent graph API is
`export_markdown(mode, MarkdownOptions { compact_tables: true, page_markers: true })`.

Image filename digests cover decoded pixels. The index digest covers all
input bytes. An absolute output directory gives absolute
image paths. Use a relative directory for portable references. Text ignores
image mode. Use a fresh directory per attachment, as existing output files can
be replaced. Keep the original for citations.

`--pdf-spacing docling` separates raised digits in identifiers such as
`I 2 C`. The default `native` uses the spacing of the PDF glyphs.
See [verified differences](DEVIATIONS.md). PDF conversion can differ in
layout and content. To serialize a previously converted Docling document,
pass that graph explicitly as the input. The converter never looks for
a saved graph alongside an attachment.

```sh
docmill convert saved.json --from docling-json --to md --image-export-mode placeholder -o out
```

Use an embedded-image JSON source to regenerate referenced assets. JSON
replay never opens external image URLs or paths. Use trusted graphs of the
supported schema version. The reader does not validate arbitrary JSON.

## Rust library

The default `docmill` crate needs neither Python nor model files. The
[runnable example](docmill/examples/ingest.rs) accepts a file and an optional
output directory. With no arguments it converts a small in-memory CSV.

```sh
cargo run --offline --locked --release -p docmill --example ingest
cargo run --offline --locked --release -p docmill --example ingest -- input.pdf out
```

Use the library from a workspace checkout with
`docmill = { path = "/path/to/docmill/docmill" }` in `[dependencies]`.

```rust
use docmill::{convert_bytes, convert_path, ImageMode, Options};
use std::sync::{Arc, atomic::AtomicBool};

fn ingest(path: &std::path::Path) -> docmill::Result<()> {
    let cancel = Arc::new(AtomicBool::new(false));
    let options = Options {
        image_mode: ImageMode::Referenced,
        page_markers: true,
        compact_tables: true,
        max_pages: Some(2_000),
        max_bytes: Some(64 << 20),
        cancel: Some(cancel.clone()),
        progress: Some(Arc::new(|done, total| eprintln!("{done}/{total}"))),
        ..Options::default()
    };
    let doc = convert_path(path, &options)?;
    let (markdown, index) = doc.markdown_with_index();
    doc.write_referenced_images("out")?;
    std::fs::write("out/document.md", markdown)?;
    std::fs::write("out/document.index.json", index.json())?;
    std::fs::write("out/document.json", doc.to_json())?;
    std::fs::write("out/document.txt", doc.to_text())?;

    let upload = convert_bytes(b"Pin,Type\nP0,Input", "pins.csv", &options)?;
    assert_eq!(upload.agent_index().counts.tables, 1);
    Ok(())
}
```

`convert_path(path, &options)` and `convert_bytes(bytes, file_name, &options)`
return `docmill::Result<Document>`. The file suffix selects the parser.
Only path-based conversion resolves local images under the source's directory.
Bytes use the basename for metadata and artifact names. Neither entry
point fetches remote images. Both support PDF, DOCX, PPTX, XLSX, CSV, TSV,
HTML and Markdown. Text formats expect UTF-8.

The library defaults to `ImageMode::Placeholder`, native PDF spacing,
joined figure labels, padded tables and no page markers. Set
`strict_docling` to suppress figure labels. The options apply to
`to_markdown()`, `to_json()` and `agent_index()`. Plain text uses
`to_text()`. The [index](INDEX.md) includes the full SHA-256 of the input.
Use `save_indexed(dir)` to write Markdown, the sidecar and any referenced
PNG assets together. `write_referenced_images(dir)` writes the relative
`<stem>_artifacts/` tree used by in-memory exports.

The optional `max_bytes` limit checks source bytes, including while reading
a path. `max_pages` counts PDF pages, slides, sheets or one logical page
for other formats. Both limits are inclusive. An over-limit input fails
as a whole. `Error` distinguishes `UnsupportedFormat`, `EncryptedPdf`,
`TooLarge`, `Cancelled`, `Parse` and `Io`. Internal guards also bound
decompression, table expansion and page complexity. These include a
million expanded table positions per document and a 256 MiB estimate
for padded table text.

The callback receives `(done, total)` in order on the caller's thread
after each completed page, including blank pages. Set the shared flag
with `cancel.store(true, std::sync::atomic::Ordering::Release)`. The
library checks it before conversion, during page extraction, between
layout pages and after callbacks. PDF margin detection first reads the
text layers across the book. Full inference runs in bounded batches.
Cancellation is cooperative and returns no partial document.

For explicit export modes use `doc.markdown(mode)` or
`doc.json_with_mode(mode)`. The latter replaces 0.1's `to_json(mode)`.
`doc.write(dir)` writes referenced Markdown. The editable Docling graph
is available as `doc.model(mode).0`. The serializer skips furniture,
resolves child references and computes the repeated table grid on JSON
export. Use `table_cells` for edits.

## Python ingester

`docmill convert input.pdf --to json -o out` writes a DoclingDocument.
A consumer with `docling_core` can load it without the Docling conversion
pipeline. The standard Python Markdown exporter skips picture children.
Read them explicitly to include diagram text in a retrieval chunk.

```python
from pathlib import Path
from docling_core.types.doc import DoclingDocument, DocItemLabel

doc = DoclingDocument.load_from_json(Path("out/input.json"))
markdown = doc.export_to_markdown()
for picture in doc.pictures:
    for ref in picture.children:
        item = ref.resolve(doc)
        if item.label == DocItemLabel.TEXT:
            for p in item.prov:
                print(picture.self_ref, p.page_no, p.bbox, item.text)
```

The [development checker](scripts/check-docling-json.py) loads every
conversion in a directory, re-exports Markdown and validates the label
references, pages, character ranges and boxes. Run it separately with a
Python interpreter that already has `docling_core` installed, for example
`python -B scripts/check-docling-json.py out`. Cargo does not run or
package this script.

## Page coordinates

`Page::number` identifies PDF pages, slides and worksheets starting at one.
`Page::name` holds the worksheet name. Native PDF cells use left, top, right
and bottom in points from the rotated crop box's upper left. JSON provenance
uses the origin specified on each box, bottom left for PDFs. Vertical
extents are estimates based on the em size. Inspect `Page::no_text` and
warnings for possible scans. An empty text layer may also indicate a blank
page or an unsupported font. No page OCR runs.

## PDF rendering and layout

Use `docmill::render_page(bytes, 1, 2.0)?` to render the first PDF page
as an RGB image at 144 dpi. The background is white. The renderer limits
each dimension to 16,000 pixels and the output to 32 million pixels.
Figure crops combine text, vector graphics and images. Captions precede
the image. Native PDF labels appear in a quoted block under it and as
ordinary text children of the JSON picture. See [PDF differences](DEVIATIONS.md)
for grouping and provenance rules.

The two builds share the API and CLI. No model directory is needed for
the default. To build the full version, point DOCMILL_MODELS at the
directory containing `heron/model.safetensors` and
`tableformer/fast/tableformer_fast.safetensors`. For checkpoint comparisons,
set `DOCMILL_TABLEFORMER=accurate` at build time to substitute
`tableformer/accurate/tableformer_accurate.safetensors`. Only the selected
variant is linked. Include NOTICE, LICENSE-APACHE and LICENSE-CDLA with
full distributions. Cargo embeds the verified bytes. No model path or network
is used by the executable at runtime. Add `--features full` to any workspace
build, test or Clippy command below, or enable `features = ["full"]` on the
library dependency. Use release mode for CPU inference.

```sh
export DOCMILL_MODELS="$(cd ../MODELS && pwd)"
cargo build --release --locked --offline --features full --target x86_64-unknown-linux-musl
RAYON_NUM_THREADS=1 target/x86_64-unknown-linux-musl/release/docmill eval ../REFERENCE -o full.md
```

The full build uses a process-wide worker pool. Set `DOCMILL_PAGES`
before the first conversion to reduce its size (1–12, capped by available
CPU parallelism). Set `RAYON_NUM_THREADS=1` to keep Candle matrix operations
single-threaded within each page. Model initialization is lazy. The worker
limit bounds simultaneous inference, while input bytes, extracted cells,
page metadata and generated assets still scale with document size.

Both builds read native PDF text. They reconstruct ruled grids first and
repeat supported spanning labels in Markdown. Full uses TableFormer on
unresolved table regions with at least four text runs. Malformed spans
and weak token coverage fall back to aligned text extraction. Page-local
reading order uses a directed graph of overlapping columns and rows.
Only full has learned labels for captions, footnotes and furniture.

## Build and verify

```sh
cargo fmt --all -- --check
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo test --offline --locked --workspace
cargo build --offline --locked --release --target x86_64-unknown-linux-musl
cargo build --offline --locked --release --target x86_64-pc-windows-msvc
```

Use a Rust toolchain with the corresponding standard library and target
linker. The MSVC build needs the Windows SDK and static CRT at build time.
The target settings in `.cargo/config.toml` request static runtime linkage.
The Windows executable uses the operating system's own DLLs.

Tests use generated examples and look for a sibling `../REFERENCE` directory.
If available, they check the version lock, compare both Markdown modes for
non-PDF inputs and reserialize upstream graphs independently of extraction.
The audit tests cover the 25 reviewed pages plus additional plots,
pinouts, register grids and equations. All-corpus index tests verify
each range in 12 export modes. Mutation tests run in isolated processes
with a time limit. The extra determinism check runs each source twice and compares both
Markdown modes and all emitted PNGs. Run it with

```sh
cargo test --release --offline --test compat repeat_corpus -- --ignored
target/release/docmill eval ../REFERENCE -o default.md
```

Evaluation reads originals from `corpus/docs` and raw exports from
`docling-raw` under the given root. Each run reports the active build.
[EVAL.md](EVAL.md) joins the two runs and describes the metrics.

## Current limits

* PDF extraction handles native text, common character maps, nested forms,
  basic tables and images. Captions or dense non-rectangular strokes help
  the default build locate drawings. Regions can include nearby prose,
  split panels, miss labels, or omit uncaptioned and very small graphics.
  Mixed columns, diagrams, complex spans, font substitutions and vertical
  scripts can produce incorrect reading order or values. Check important
  cells against the original page.
* Office readers handle common parts and use cached spreadsheet values.
  Custom number and date formats, formulas without cached values, master
  styles, charts, tracked edits and floating content may lose detail.
* Static HTML and Markdown conversion does not run scripts or render CSS.
  Inputs and output are processed in memory. For untrusted uploads use
  application-level resource limits and treat generated links as untrusted.

The full-only numerical tests use a generated page and an original
four-row limits table in `docmill/tests/fixtures`. Setting
`DOCMILL_CORPUS` to an absolute path to the reference corpus also enables
the local two-pinout region check and a ten-crop TableFormer comparison. For example, after setting DOCMILL_MODELS
as above, run

```sh
DOCMILL_CORPUS="$(cd ../REFERENCE/corpus && pwd)" RAYON_NUM_THREADS=1 \
    cargo test --offline --locked --workspace --features full --release
```
