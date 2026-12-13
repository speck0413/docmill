# Changelog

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
