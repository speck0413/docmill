# docmill

A Rust library and CLI for converting local attachments to Markdown and PNG
assets offline. This first phase ports Docling conventions and uses geometric
PDF layout heuristics. See [the design](PLAN.md), [measurements](EVAL.md),
[dependencies](DEPENDENCIES.md) and [attribution](NOTICE).

## Use

```sh
cargo build --release --offline --locked
target/release/docmill convert input.pdf -o converted
target/release/docmill eval ../REFERENCE/corpus -o EVAL.md
```

The first command requires the locked crates in the Cargo cache. The executable
needs no downloads, models or external conversion tools. Use a fresh directory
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

Tests generate tiny original inputs. Evaluation recursively pairs originals
with sibling `<stem>.docling.md` files. It parses GFM, ignores image labels,
link destinations and markup, normalizes Unicode (NFKC), lowercases and
compares multisets with Dice overlap, 200 × intersection / combined size.
Text uses consecutive alphanumeric word pairs with a start sentinel. This
captures local ordering but may miss large block moves. Cell scores use
nonempty normalized strings with whitespace collapsed. Position adds exact
page, table ordinal, row and column, so one missed table can shift later
matches. Counts measure structure, not asset content or visual fidelity.

## Current limits

* PDF extraction handles native text, common character maps, nested forms,
  basic tables and raster images. Vector-only drawings are not rendered.
  Mixed columns, diagrams, complex spans, font substitutions and vertical
  scripts can produce incorrect reading order or values. Check important
  cells against the original page.
* Office readers handle common parts and use cached spreadsheet values.
  Custom number and date formats, formulas without cached values, master
  styles, charts, tracked edits and floating content may lose detail.
* Static HTML and Markdown conversion does not run scripts or render CSS.
  Inputs and output are processed in memory. For untrusted uploads use
  application-level resource limits and treat generated links as untrusted.
