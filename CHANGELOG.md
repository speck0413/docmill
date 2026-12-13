# Changelog

## 0.2.1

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
