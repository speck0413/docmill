# docmill

A Rust library and CLI for converting local attachments to Markdown and PNG
assets offline. The default PDF pipeline uses geometric layout heuristics.
The optional full build adds neural layout and table recognition. See [the design](PLAN.md), [measurements](EVAL.md),
[dependencies](DEPENDENCIES.md) and [attribution](NOTICE).

## Use

```sh
cargo build --release --offline --locked
target/release/docmill convert input.pdf -o converted
target/release/docmill eval ../REFERENCE/corpus -o EVAL.md
```

The first command requires the locked crates in the Cargo cache. The executable
needs no downloads, external model files or conversion tools. Use a fresh directory
per attachment. The example writes `converted/input.md` and, when present,
`converted/input_assets/image_000000.png` and subsequent files. Existing output
files with the same names are replaced. Keep the original document for citations.

For Prism, depend on the library at `docmill/`.

```rust
let document = docmill::convert(path)?;
let markdown = document.to_markdown();
for asset in &document.assets {
    // Store asset.png under asset.path relative to the Markdown file.
}
for warning in &document.warnings {
    eprintln!("{warning}");
}
```

Use `docmill::parse("pdf", bytes)` for in-memory inputs. Only path-based
conversion resolves local image references under the source's directory.
Neither API fetches remote images. Both support PDF, DOCX, PPTX, XLSX,
CSV, TSV, HTML and Markdown. Text formats expect UTF-8.

PDF pages, slides and worksheets begin with `<!-- page: N -->` (one-based).
`Page::name` holds the worksheet name. PDF cells use [left, top, right, bottom]
boxes in points relative to the rotated crop box. The vertical extents are
estimates based on the em size. Inspect `Page::no_text` and warnings for
possible scans. An empty text layer can also indicate a blank page or an
unsupported font. No OCR runs.

## PDF rendering and layout

Use `docmill::render_page(bytes, 1, 2.0)?` to render the first PDF page
as an RGB image at 144 dpi. The background is white. The renderer limits
each dimension to 16,000 pixels and the output to 32 million pixels.
Figure crops combine text, vector graphics and images. Captions precede
the image and native labels follow it as a searchable quote when available.
The cells remain accessible on the page.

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
RAYON_NUM_THREADS=1 target/x86_64-unknown-linux-musl/release/docmill eval ../REFERENCE/corpus -o full.md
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

Default tests generate tiny original inputs. Evaluation recursively pairs originals
with sibling `<stem>.docling.md` files. It parses GFM, ignores image labels,
link destinations and markup, normalizes Unicode (NFKC), lowercases and
compares multisets with Dice overlap, 200 × intersection / combined size.
Text uses consecutive alphanumeric word pairs with a start sentinel. This
captures local ordering but may miss large block moves. Ordered uses
longest common token subsequences within matching page numbers. Sum those
lengths and divide twice that sum by the total token count on both sides.
An unpaginated input uses one sequence. Cell scores use
nonempty normalized strings with whitespace collapsed. Position adds exact
page, table ordinal, row and column, so one missed table can shift later
matches. The same-page figure score sums the smaller figure count on each page across
the file. It measures placement without checking crop content. Times cover
conversion before serialization and scoring. Each eval run reports the
active build. EVAL.md joins the two runs by input file.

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
