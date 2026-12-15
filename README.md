# docmill

A Rust library and CLI for converting local attachments to Markdown, JSON, text and PNG
assets offline. Keep a topic's originals and search index in one
[attachment library](#searchable-attachment-libraries). The default PDF pipeline uses geometric layout heuristics.
The optional full build adds neural layout and table recognition. See [the design](PLAN.md), [measurements](EVAL.md),
[dependencies](DEPENDENCIES.md) and [attribution](NOTICE).

## Use

Build from the locked offline cache with `cargo build --release --offline --locked`.
Replace `docling FILE` with `docmill convert FILE`. The convert command accepts one local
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

## Searchable attachment libraries

Keep one `.dml` file per chat or topic. `docmill lib` embeds the original
attachments and caches their agent Markdown, [navigation index](INDEX.md)
and searchable chunks. It works offline with the default build. Search
uses BM25 without model weights. See the [v2 format](library/FORMAT.md)
and the [runnable Rust example](library/examples/collection.rs).

Try a small collection in a fresh directory.

```sh
printf 'Signal,Standby current\nSENSE_EN,35µA\nADC_EN,120µA\n' > limits.csv
docmill lib topic.dml add limits.csv
docmill lib topic.dml list --json
docmill lib topic.dml search '35 uA' --kind table
docmill lib topic.dml read 1 --chunk 1 --max-bytes 2048 --json
docmill lib topic.dml read 1 --table '#/tables/0'
docmill lib topic.dml raw 1 -o recovered.csv
docmill lib topic.dml rm 1
```

`add` creates a missing collection and otherwise appends one document.
Documents already in the collection are never converted again. Each
attachment gets a new integer ID.
Names may repeat. `--name NAME` changes the display name. `--max-bytes N`
and `--max-pages N` set input limits. Both path and byte inputs convert the
exact attachment bytes without following local image paths. Use
`--by-reference` only for a durable local file. The collection then records
its absolute path, size and SHA-256. Cached search and reading still work if
it moves. Extraction requires the original path to match the saved digest.

To store a conversion made earlier, pass its Markdown and the index that
`docmill convert --index` wrote with the library profile. Add the original
with `--original` to keep it, or leave it out to store the conversion alone.
Such a document lists `"has_original": false` and `size` 0, shows
`[no original]` in plain listings, and `raw` fails with a clear error.
`import` copies every live document of another collection, without
converting, and creates the target if needed.

```sh
docmill convert manual.pdf --index --image-export-mode placeholder \
  --page-markers --compact-tables -o converted
docmill lib topic.dml add converted/manual.md --index converted/manual.index.json
docmill lib merged.dml import topic.dml
```

Use `docmill lib --help` for syntax. Plain results put the page before the
document ID, line range, chunk ID and score. Search accepts `--doc ID`,
`--pages A-B`, `--kind text|table|figure` and `--limit N` (default 5).
For example, `docmill lib chat.dml search 'GPIO_A0' --pages 3-12 --json`
returns an array of hits. Use the returned `doc_id` and `chunk_id` with
`read ID --chunk C`. A searchable table chunk repeats the header. A figure
chunk includes its caption and the label rows extracted from the source.

- `read ID` accepts one of `--page P`, `--lines A-B`, `--chunk C`,
  `--table T` or `--figure F`. Pages, lines and chunks start at one.
  Ranges include both endpoints. Table and figure IDs use the index's
  `#/tables/0` and `#/pictures/0` forms or the zero-based suffix.
  `--max-bytes` defaults to 4096 and rounds down to complete UTF-8.
- `raw ID` writes exact bytes to stdout. `-o PATH` streams to a new file.
  Extraction verifies SHA-256. No existing output path is overwritten.
- `rm ID` removes the document from the live directory and search
  statistics. **Old commits and original bytes remain in the file.**
  To exclude that history, import into a fresh collection, which copies
  only the live documents. Treat collections as private, trusted files. On Unix,
  creation of collections and extracted originals requests mode `0600`.
  Keep a collection on a local filesystem with reliable locking and sync.

### Machine-readable CLI

Every command supports `--json`. Read one JSON value from stdout on
success. A failure exits nonzero and reports `{"error":"..."}` on stderr.
`add` returns document metadata, and `list` and `import` an array of the
same objects.
A search hit includes `doc_id`, `name`, `chunk_id`, `kind`, nullable
`item_id`, `page`, `first_line`, `last_line`, `heading_path`, `snippet`
and `score`. A read returns `doc_id`, `page`, `first_line`, `last_line`,
`text` and `truncated`. The range still describes the full selection.
`raw` returns `doc_id` with `base64` or, with `-o`, `path`.
`rm` returns `{"removed":1}` for ID 1.

A caller can search and read without bindings. This example assumes
`topic.dml` still contains the sample attachment.

```python
import json
import subprocess

def library(*args):
    return json.loads(subprocess.check_output(
        ["docmill", "lib", "topic.dml", *map(str, args), "--json"]
    ))

for hit in library("search", "35 uA", "--limit", 3):
    part = library("read", hit["doc_id"], "--chunk", hit["chunk_id"])
    print(hit["name"], part["page"], part["text"])
```

### Linking the collection crate

Add `docmill-library = { path = "/path/to/docmill/library" }` to the
caller's dependencies. The crate and converter inherit the workspace
version. The following assumes `topic.dml` already exists.

```rust
use docmill_library::{AddOptions, Library, Read, SearchOptions};

fn attach(bytes: &[u8]) -> docmill_library::Result<()> {
    let lib = Library::open("topic.dml")?;
    let doc = lib.add_bytes(bytes, "manual.pdf", &AddOptions::default())?;
    let opts = SearchOptions { doc: Some(doc.id), ..Default::default() };
    for hit in lib.search("ALERT/RDY", &opts)? {
        let passage = lib.read(hit.doc_id, Read::Chunk(hit.chunk_id), 2048)?;
        println!("p{}  {}", hit.page, passage.text);
    }
    Ok(())
}
```

Use `Library::create` for a new file, `add_path` for a local input or
`add(Source::Path(path), display_name, &options)` to set its display name.
Every add appends and never converts the documents already stored.
`add_converted(Converted { name, markdown, index, original }, &options)`
stores a conversion made with `Library::conversion_options()`, with or
without its original. `import(&other, &options)` and
`import_document(&other, id, &options)` copy documents from another
collection without converting them. For a document stored without its
original, `DocumentInfo::has_original` is false and `raw` and `materialize`
return `Error::NoOriginal`.
`AddOptions` accepts a page-progress callback, a shared atomic cancellation
flag and input limits. Cancellation before publication returns
`Error::Cancelled`. Each operation reads a committed snapshot. Readers
can share a handle while a writer adds documents.

`info` and `list` expose metadata. `markdown`, `index` and `raw` load the
corresponding full value for one document. `materialize` streams an
original to a new path. Search and capped reads use bounded buffers.
Ingestion still needs memory for one conversion. An external ranker can
implement `Retriever` and call `resolve_hit` to turn a document ID, chunk
ID and score into the same citation and snippet.

```sh
cargo run --offline --locked --release -p docmill-library --example collection
cargo run --offline --locked --release -p docmill-library --example collection -- chat.dml input.pdf 'I²C'
DOCMILL_BENCH=1 cargo test --offline --locked --release -p docmill-library --test corpus -- --nocapture
cargo test --offline --locked --release -p docmill-library --test durability -- --include-ignored
```

The corpus test skips when the external originals are absent. It checks
chunk and page coverage, raw bytes, table and figure IDs and 45
[known-answer queries](library/tests/corpus.rs). `DOCMILL_BENCH=1` also
runs a separate process for latency and, on Linux, peak RSS. The extra
durability test crosses two directory growth boundaries.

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
as a whole. PDFs encrypted with an empty user password (permissions only)
open normally; `EncryptedPdf` means a password is required.
`Error` distinguishes `UnsupportedFormat`, `EncryptedPdf`,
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
extents are estimates based on the em size. Inspect `Page::no_text`,
`Page::ocr` and warnings for possible scans. An empty text layer may also
indicate a blank page or an unsupported font. Cells recognized by OCR use
the font name `OCR`; see [OCR](#ocr).

## PDF rendering and layout

Use `docmill::render_page(bytes, 1, 2.0)?` to render the first PDF page
as an RGB image at 144 dpi. The background is white. The renderer limits
each dimension to 16,000 pixels and the output to 32 million pixels.
Figure crops combine text, vector graphics and images. Captions precede
the image. Native PDF labels appear in a quoted block under it and as
ordinary text children of the JSON picture. See [PDF differences](DEVIATIONS.md)
for grouping and provenance rules.

The builds share the API and CLI. No model directory is needed for
the default. The `ml` build has layout and table recognition and loads
the weights at run time: from the files set with `set_model_paths`
(`ModelPaths`: OCR detection, OCR recognition, layout, table), else from
`$DOCMILL_MODELS` (`heron/model.safetensors` and
`tableformer/fast/tableformer_fast.safetensors`, or a role's set path).
Without a layout model it uses the heuristic layout and gives the
default build's output; a model that appears later
is used from the next conversion. It is about 2.6 MB larger than the
default; full is about 350 MB larger. To build the full version, point DOCMILL_MODELS at the
directory containing `heron/model.safetensors`,
`tableformer/fast/tableformer_fast.safetensors` and the two OCR models
in `ppocr/` (see [OCR](#ocr)). For checkpoint comparisons,
set `DOCMILL_TABLEFORMER=accurate` at build time to substitute
`tableformer/accurate/tableformer_accurate.safetensors`. Only the selected
variant is linked. Include NOTICE, LICENSE-APACHE and LICENSE-CDLA with
full distributions. Cargo embeds the verified bytes. No network is used at run time, and no
model path is needed (a path set with `set_model_paths` still wins). Add `--features full` to any workspace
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

## OCR

Scanned or image-only pages have no text layer. docmill recognizes their
text with PP-OCRv6 (the PaddleOCR models that Docling runs through
RapidOCR), on the pure-Rust rten engine: no Python, ONNX Runtime,
Tesseract or other system library. `--ocr` (`Options::ocr`) selects when:

* `auto` (default): pages with no text, or whose text is mostly
  undecodable or private-use glyphs, and raster pictures covering at
  least 5% of a page. A good text layer is never replaced. Words found
  in a picture, where the text layer has none, become the picture's
  text children in JSON and its quoted labels in Markdown, like native
  figure labels. A scanned page keeps its picture; its recognized text
  is the page's body. A scanned page with only a few words on it, such
  as a drawing sheet, counts as a page without text: its words go with
  the picture.
* `off`: never.
* `force`: every page's text layer is replaced by recognized text.

The full build embeds the models. The default and ml builds embed none:
they use the files set with `set_model_paths`, else
`$DOCMILL_MODELS/ppocr/PP-OCRv6_det_small.onnx` and
`PP-OCRv6_rec_small.onnx`, at run time when present, and otherwise skips
OCR with one warning, `OCR skipped on N page(s): ...`. Pages render at
216 dpi for OCR, as in Docling. On an 8-page scanned test set made from
datasheet pages, recall of the original text layer's characters was
0.90 (Docling 2.157 with RapidOCR: 0.90) at about 1 to 1.5 seconds per
page on a 32-thread CPU (Docling: about 7). Several pages or pictures are
recognized at once. Picture OCR costs a fraction of a second per raster
picture on documents that do have a text layer; `--ocr off` skips it.

Models: PP-OCRv6_det_small.onnx and PP-OCRv6_rec_small.onnx from
https://www.modelscope.cn/models/RapidAI/RapidOCR (v3.10.0,
`onnx/PP-OCRv6/det` and `onnx/PP-OCRv6/rec`), Apache License 2.0
(PaddleOCR models, ONNX conversion by RapidOCR). Redistribution in the
full binary is permitted; see NOTICE for attribution and SHA-256 digests.
The recognition alphabet is read from the model's ONNX metadata.

Every page without a usable text layer is reported, with or without OCR:

* a warning per page on stderr (`Document::warnings`), starting
  `page N: no extractable text` when no text was found, or reading
  `page N: no usable text layer, text recognized by OCR`;
* in JSON, the page entry `pages.<N>.docmill__text_layer` is `"none"`
  (no text found) or `"ocr"` (text came from OCR). Docling's page model
  ignores the key. Pages with a native text layer omit it;
* when no text was found, a `[Page N has no text layer]` text item whose
  `meta.docmill__no_text_layer` is true.

`--strict-docling` omits the JSON key and the marker item, not the
warnings.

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
* OCR recognizes horizontal printed text. Rotated or handwritten text,
  very small print and text over busy backgrounds may be missed or
  misread. OCR words are not checked against a dictionary.
* Program listings are found from monospaced fonts (by name or equal
  glyph widths) and line structure. They become code items with their
  line breaks, indentation and printed line numbers, and the source path
  printed above them as the first line. Monospaced tables without code
  punctuation stay tables.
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

Other external checks are also optional and are skipped unless their
roots are set: `DOCMILL_TRUTH` (real-page battery truth directory holding
`cases.jsonl`), `DOCMILL_TRAIN_PDFS` (extra battery inputs and the
datasheets for `docmill-battery --figures`, which scores picture boxes
against `battery/figures.jsonl`),
`DOCMILL_FINDINGS` (integration findings and stores) and
`DOCMILL_ORIGINALS` (original HTML for the store comparison).
