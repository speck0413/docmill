# docmill

A Rust library and CLI for converting local attachments to Markdown, JSON, text and PNG
assets offline. The default PDF pipeline uses geometric layout heuristics.
The optional full build adds neural layout and table recognition. See [the design](PLAN.md), [measurements](EVAL.md),
[dependencies](DEPENDENCIES.md) and [attribution](NOTICE).

## Use

Build from the locked offline cache with `cargo build --release --offline --locked`.
Replace `docling FILE` with `docmill convert FILE`. The CLI accepts one local
source and one output format per invocation.

```sh
target/release/docmill convert input.pdf --to md --image-export-mode placeholder -o converted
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
| `-o DIR` or `--output DIR` | Destination directory, current directory by default |

For smaller retrieval payloads, use `--to md --image-export-mode placeholder
--compact-tables`. This applies Docling's compact table convention, removing
alignment padding without rewriting values. Add `--page-markers` for
`<!-- page: N -->` at transitions between pages with provenance. Both flags
are Markdown-only and off by default. The equivalent graph API is
`export_markdown(mode, MarkdownOptions { compact_tables: true, page_markers: true })`.

The digest covers decoded pixels. An absolute output directory gives absolute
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

```rust
let doc = docmill::convert(path)?;
let graph = doc.model(docmill::ImageMode::Placeholder);
let markdown = graph.markdown(docmill::ImageMode::Placeholder);
let with_pages = graph.anchored(docmill::ImageMode::Placeholder);
let text = graph.text();
let json = graph.json();
```

`doc.to_markdown()` uses placeholder mode, matching `export_to_markdown()`.
`doc.write(dir)` writes referenced Markdown. Use `doc.save(dir, format, mode)`
for the other exports. Markdown has no default page breaks or appended
newline. The serializer walks the body's child references, skips furniture
and resolves inline runs, captions, rich table cells and picture references.
The JSON tree is accessible as `graph.0`. The repeated table grid is computed
on JSON export. Use `table_cells` for edits.

Use `docmill::parse("pdf", bytes)` for in-memory inputs. Only path-based
conversion resolves local image references under the source's directory.
Neither API fetches remote images. Both support PDF, DOCX, PPTX, XLSX,
CSV, TSV, HTML and Markdown. Text formats expect UTF-8.

`Page::number` identifies PDF pages, slides and worksheets starting at one.
`Page::name` holds the worksheet name. Native PDF cells use left, top, right
and bottom in points from the rotated crop box's upper left. JSON provenance
uses the origin specified on each box, bottom left for PDFs. Vertical
extents are estimates based on the em size. Inspect `Page::no_text` and
warnings for possible scans. An empty text layer may also indicate a blank
page or an unsupported font. No OCR runs.

## PDF rendering and layout

Use `docmill::render_page(bytes, 1, 2.0)?` to render the first PDF page
as an RGB image at 144 dpi. The background is white. The renderer limits
each dimension to 16,000 pixels and the output to 32 million pixels.
Figure crops combine text, vector graphics and images. Captions precede
the image. The JSON picture subtree and native page cells retain labels
without adding extra paragraphs to Markdown.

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
The extra determinism check runs each source twice and compares both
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
