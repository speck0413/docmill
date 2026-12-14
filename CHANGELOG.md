# Changelog

## 0.3.2 - 2026-12-14

### Fixed

- PDF progress now advances while pages are being read. Text extraction and
  OCR fill the first half of the page count and layout fills the second, so
  `done` rises steadily across the whole conversion instead of staying near
  the start until layout. `done` never goes back and ends at `total`; the
  callback signature is unchanged.

## 0.3.1 - 2026-12-13

### Added

- `Library::add_converted` stores a document already converted by docmill
  (its Markdown and agent index), with or without the original, without
  converting it again. `Library::conversion_options` returns the profile
  that `add` converts with.
- `Library::import` and `Library::import_document` copy documents from
  another collection without converting them. The stored conversion is
  copied byte for byte, embedded originals are verified and copied, and
  references stay references. Each document is its own transaction.
- `docmill lib FILE import OTHER` and `docmill lib FILE add MARKDOWN
  --index INDEX.json [--original PATH]`.
- `DocumentInfo::has_original`. It is false for a conversion stored
  without its original. `raw` and `materialize` then fail with the new
  `Error::NoOriginal` instead of returning other bytes, and plain
  `docmill lib list` shows `[no original]`.

### Changed

- Library format version 2. It adds `has_original` and is otherwise
  unchanged. New collections are version 2. Version 1 collections stay
  readable and appendable, and stay version 1 until a document without
  its original is added; that add first changes the version byte, which
  is crash-safe. docmill 0.3.0 cannot open version 2 collections.
- `docmill lib FILE add` documentation states that it appends; documents
  already in the collection are never converted again.

## 0.3.0 - 2026-12-13

### Added

- OCR for scanned and image-only PDF pages, and for pages whose text is
  mostly undecodable glyphs, with PP-OCRv6 on the pure-Rust rten engine.
  Raster pictures covering at least 5% of a page are read too; their
  words become the picture's text children, as do those of a scanned
  page holding only a few words, such as a drawing sheet, which stays a
  picture. A good text layer is never
  replaced. `--ocr auto|off|force` (`Options::ocr`, default auto) selects
  when. The full build embeds the models; the default build uses them
  from `$DOCMILL_MODELS/ppocr/` when present and otherwise skips OCR with
  one warning.
- Pages without a usable text layer are reported in JSON as
  `pages.<N>.docmill__text_layer` (`"none"` or `"ocr"`), as well as by
  the per-page warning and marker item.

### Changed

- A page whose glyphs are mostly undecodable is read by OCR when models
  are available, instead of failing the conversion. It still fails when
  OCR reads less than half as many characters as the page has glyphs.

### Fixed

- Program listings (C SDK examples, register snippets, shell and
  assembler examples) become code items, fenced in Markdown with their
  line breaks, indentation and line numbers, never tables. A listing is
  found from monospaced fonts, by name or by equal glyph widths, and from
  its line structure; its source path line ("Pico Examples: ...") stays
  as the first line, as in Docling. A frame or a line-number divider no
  longer makes a two-column table. In the full build the font and line
  evidence outranks the layout model's table or picture region, and the
  model's own code regions keep their indentation.
- Figure captions in capitals ("FIGURE 2-1:"), without a stop or a space
  ("Fig.3 Pulse Waveform", "Figure 5 Typical Application", "图1 典型应用")
  or with a dash ("Figure 4 - Enable") are recognised; a sentence such as
  "Figure 3 shows" is not. A caption broken into kerned runs inside its
  label ("Fig", ".8 Safe O", "perating") is joined.
- Default build: two drawings side by side or stacked, each over its own
  figure label, become two pictures when they were read as one region. An
  image that holds both drawings, with a caption under each half, is cut
  along the blank gutter between them and each part is trimmed to its ink.
- Default build: on a page whose captions are titles above their
  drawings, each caption takes the drawing below it.
- Default build: a QR code drawn as small filled squares, painted as a
  stencil mask or placed as a small image in a page corner is kept as a
  picture.
- Default build: a blank text run no longer ends the drawing above a
  caption, and captioned plots only merge into one montage when none of
  them spans the page width.
- Default build: a part name set larger than the caption inside a
  schematic, with wires on both sides, no longer cuts the drawing short
  or loses it; only a heading without linework beside it bounds a
  drawing above its caption.
- Default build: drawings standing side by side with a blank gutter
  through their full height, such as two package pin maps, become
  separate pictures, and stacked titles over them stay in the crop.
- Default build: the stacked rows of a timing diagram, drawn with square
  edges only, join the waveform above them in one picture.
- A reference such as "Figure 13)." at the start of a line is no longer
  taken for a caption.
- Figure captions set as a separate label run and number ("Figure" then
  "2-1.") and Chinese "图 N." captions are recognised, and a caption whose
  title follows on the same line is no longer treated as a bare label.
- Full build: a numbered caption that the layout model left without a
  picture gets the drawing next to it, recovered from the linework, and
  that drawing replaces the text, table and form regions the model read
  inside it. A ruled frame that holds numbered figures is no longer read
  as a table.
- Link underlines and sentences inside a figure frame no longer widen a
  drawing's crop.
- Default build: a drawing's crop no longer takes in neighbouring body
  text, captions or numbered headings that are set one word per run, and
  a caption's drawing is recovered across wider blank bands between its
  parts, bounded by the running text above it.
- A body line at the top of a page is no longer dropped as a running head
  when its words, set as separate runs, also occur at that height on
  other pages. This also keeps contents entries on contents pages.
- Full build: a drawing that fills the page is kept when the page's own
  linework frames it, and a drawing frame holding dimension tables still
  yields the drawing.
- Default build: plot axes split a region holding several plots, trim a
  region that spills into a neighbouring plot and add plots that were
  missed, including plots in their own box and captures without tick
  values.

### Added

- `docmill-battery --figures` scores picture boxes against hand-checked
  figure boxes on real datasheet pages (train and validation splits),
  found through `DOCMILL_TRAIN_PDFS`.

## 0.3.0

All crates (docmill, docmill-cli, docmill-library, docmill-battery) now
share the workspace version. The unreleased 0.2.1 work is part of this
release.

### Added

- [docmill-library](library/FORMAT.md) stores original attachments,
  agent-profile Markdown, navigation indexes and structural chunks in one
  crash-recoverable file per collection. Optional path references are
  checked against the original size and SHA-256.
- Bounded BM25 search handles engineering identifiers, joined and separated
  units, micro and ohm symbols, and superscripts. Results cite pages,
  headings and Markdown lines. Capped reads select pages, lines, tables,
  figures or chunks. A retrieval trait supports external ranking.
- `docmill lib FILE add|list|search|read|raw|rm` supports text and JSON.
  See the [embedding example](library/examples/collection.rs) and
  [CLI guide](README.md#searchable-attachment-libraries).
- Recovery, concurrent access, corpus coverage and known-answer tests,
  with an optional isolated search and read benchmark.
- PDF figures follow painted arrows to block labels, waveform lanes and
  measured edges, keep numbered terminal associations and pair stacked or
  inline component values by unit and position.
- The development battery generates seeded PDF booklets and scores
  geometry, cells, continuation tables, curves, arrows and pin links.
- PDFs encrypted with an empty user password open without a password.

### Fixed

- CID fonts: codes are sized by the CMap codespace bytes, predefined CJK
  encodings and collections (GB1, Japan1, CNS1, Korea1) decode through
  embedded CMaps, ToUnicode ranges handle surrogate pairs and mixed code
  lengths, `.notdef` fillers no longer count as text, and an unknown
  encoding CMap fails per page instead of guessing characters.
- Every page without a text layer is reported again as
  `page N: no extractable text`.
- Figure boxes use an image's drawn bounds rather than its padded render
  window. In the full build the layout model's pictures are kept;
  vector heuristics only split or add drawings it missed, and drawings
  inside ruled frames stay pictures.
- Inset drawings, vector networks, tiled images, framed sheets, repeated
  plot frames, segmented register rails, linked footers, dotted contents,
  tracked words, faux-bold overprints and painted grid boundaries.
- HTML honors declared encodings and keeps inline and definition-list
  structure; worksheets keep merged titles; slide notes are opt-in.
- Tests and the battery find optional external data only through
  `DOCMILL_*` variables and skip it when unset.

### Changed

- Continued tables keep only the rows printed on their own page; the
  preceding page's header is no longer repeated, matching Docling.

## 0.2.0

### Added

- The Rust embedding API accepts paths or named bytes, reports typed errors,
  supports size and page limits, and exposes progress and cooperative
  cancellation. See the [example](docmill/examples/ingest.rs).
- `--index` and `Document::agent_index()` describe the exact Markdown lines
  for pages, headings, tables and figures. [Schema v1](INDEX.md) includes
  captions, header cells, figure labels, counts and a source SHA-256.
- PDF figures carry native text as child items with page and bounding box
  provenance. Markdown places the labels with the figure.
  `--strict-docling` suppresses these additions.
- A development-only Python check exercises DoclingDocument loading, picture
  child references and Markdown export with `docling_core`.
- `docmill --version` identifies the build. `docmill convert --help`
  lists available export options.

### Fixed

- Join subscript and superscript runs, preserve minus signs and recover
  text in formulas, timing diagrams and engineering drawings.
- Reassemble captions across font changes. Keep drawing legends in order
  and separate them from ruled tables.
- Separate adjacent plots, join rotated axis titles, pair pin numbers with
  names and preserve bit assignments in register tables.
- Preserve trailing table rows, align subcolumns and recover headers on
  continued tables with matching columns and consecutive row numbers.
- Bound sparse table expansion and handle malformed attachments at the
  conversion boundary.

### Changed

- `Document::to_json()` uses the configured image mode. Call
  `json_with_mode(mode)` for the explicit mode previously passed to
  `to_json(mode)`.
