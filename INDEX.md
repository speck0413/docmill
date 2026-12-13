# Markdown index, version 1

`docmill convert FILE --index -o out` writes `out/<stem>.md` and
`out/<stem>.index.json`. Add `--image-export-mode placeholder` for small
files or `referenced` for PNGs on disk. The default CLI mode embeds PNGs.
The index describes the exact export, including any `--page-markers`,
`--compact-tables` or `--strict-docling` settings. Regenerate it after
changing the Markdown. The CLI rejects `--index` for JSON or text output.

In Rust, `doc.agent_index()` describes `doc.to_markdown()`.
`doc.markdown_with_index()` returns both in one traversal and
`doc.save_indexed(dir)` writes both files plus any referenced PNGs.
`AgentIndex` supports Serde and `.json()`.

## Coordinates

Count lines from **1**, including blank lines. Both endpoints are inclusive.
For a nonempty range `r`, read
`&markdown.lines().collect::<Vec<_>>()[r.first_line - 1..r.last_line]`.
A single-line range has equal endpoints. A terminal newline adds no extra
line. Markdown is UTF-8 with LF separators.

Pages count from 1. A PDF page, PowerPoint slide or Excel worksheet is
one page. Other formats have a single logical page. Page ranges begin
with the page marker if one is emitted, otherwise with the first line
of content. They end with the last emitted line on the page. Blank
separators between pages are outside both ranges. A page with no emitted
content maps to JSON `null`. Unpaginated sources have no page markers.

## Fields

Version 1 uses JSON integers for counts, numbers and line coordinates.
Readers should ignore unknown fields and check `version` before use.
Arrays follow emission order. IDs are Docling self-references, stable
across render options for the same graph. Use the source digest to
distinguish documents.

| Field | Meaning |
|---|---|
| `version` | Integer schema version, currently `1`. |
| `source.file_name` | Input basename including its extension. |
| `source.sha256` | All 64 lowercase hex digits of SHA-256 over the input bytes. Replay hashes the supplied JSON file. |
| `counts` | `pages` including empty pages, Markdown `lines`, `headings`, `tables`, `figures` and total figure `labels` including duplicates. |
| `pages` | Object keyed by decimal page number. Each value contains `first_line` and `last_line`, or is null. |
| `headings[]` | `level` from 1 to 6, rendered `text` after the hashes and space, `line` and `page`. Markdown escapes and inline formatting are preserved. |
| `tables[]` | `id`, nullable `caption`, ordered distinct `pages`, `first_line`, `last_line`, `header` (array of strings) and `row_count` (data rows only). |
| `figures[]` | `id`, nullable `caption`, `page`, `first_line`, `last_line` and `labels` (array of strings). |

Table ranges include the header and separator. Header cells match the
rendered row with padding removed, including escapes such as `&#124;`.
Merged headers use the same folding as the Markdown. A continued table
rendered as separate page fragments has an entry for each fragment.
One graph item with provenance on multiple pages lists every page.
Figure ranges start at the placeholder or image link and extend through
the last label line. They include the blank line before a label block.
Captions and footnotes are outside both kinds of range. Caption text
and labels are unescaped source strings. Multiple captions join with a
space. Label order and repetitions matter for waveforms. Use each
picture's JSON text children for the corresponding bounding boxes.

## Reproducible example

Save the following as `ports.html` without a trailing newline.

```html
<h1>Ports</h1><table><caption>Input</caption><tr><th>Pin</th><th>Mode</th></tr><tr><td>A0</td><td>Read</td></tr></table><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==">
```

Run `docmill convert ports.html --index --compact-tables --image-export-mode placeholder -o out`.
The resulting `ports.md` has nine lines.

```markdown
# Ports

Input

| Pin | Mode |
| - | - |
| A0 | Read |

<!-- image -->
```

The matching `ports.index.json` has these values.

```json
{
  "version": 1,
  "source": {
    "file_name": "ports.html",
    "sha256": "ca7b64e41c3ee5d1424d8f2178184c3b43c5e3771dccee76507c7cac5eb44ecc"
  },
  "counts": {"pages": 1, "lines": 9, "headings": 1, "tables": 1, "figures": 1, "labels": 0},
  "pages": {"1": {"first_line": 1, "last_line": 9}},
  "headings": [{"level": 1, "text": "Ports", "line": 1, "page": 1}],
  "tables": [{
    "id": "#/tables/0", "caption": "Input", "pages": [1],
    "first_line": 5, "last_line": 7, "header": ["Pin", "Mode"], "row_count": 1
  }],
  "figures": [{
    "id": "#/pictures/0", "caption": null, "page": 1,
    "first_line": 9, "last_line": 9, "labels": []
  }]
}
```
