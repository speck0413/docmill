# Verified PDF differences

This ledger records the cases where we prefer the native evidence over
Docling's reading. The rest of the PDF mismatches in [EVAL.md](EVAL.md)
are unresolved extraction differences. Do not assume that a mismatch is a
correction. Page numbers count physical pages from one. Positions below
are in points from the left or top of the page, available in
`Document.pages[page - 1].cells`. Only short identifiers, units and
measurements are given here.

## Raised digits

The following entries all compare Docling's `I 2 C` with the printed
I²C, encoded as contiguous `I`, raised `2`, `C` glyph runs. The default
emits the searchable identifier `I2C`. X gaps at both boundaries are at
most 0.13 pt in the source triples. For example, on TMP102 page 1 the
first run ends at 237.60, the 75% size digit runs from 237.60 to 241.77
and the next run starts at 241.77. On ADS1115 page 1 the corresponding
positions are 299.71 and 304.84. Spaces would split a single bus name.
Counts refer to occurrences in the raw body, including tables. Additional
labels inside illustrations are outside the Markdown comparison.

| PDF | Page | Spaced occurrences |
|---|---:|---:|
| TMP102 | 1 | 2 |
| TMP102 | 8 | 3 |
| TMP102 | 12 | 1 |
| TMP102 | 23 | 1 |
| ADS1115 | 1 | 3 |
| ADS1115 | 2 | 1 |
| ADS1115 | 3 | 7 |
| ADS1115 | 6 | 2 |
| ADS1115 | 12 | 1 |
| ADS1115 | 17 | 5 |
| ADS1115 | 18 | 1 |
| ADS1115 | 19 | 14 |
| ADS1115 | 20 | 9 |
| ADS1115 | 24 | 1 |
| ADS1115 | 28 | 6 |
| ADS1115 | 31 | 5 |
| ADS1115 | 32 | 6 |
| ADS1115 | 33 | 1 |
| ADS1115 | 41 | 1 |

Builds with the `docling` feature take their text from docling-parse,
which spaces these runs, and then apply the same join as a post-step
(`src/docling/raised.rs`): a raised run touching letters on both sides,
or a lowered run touching the run it hangs from, is joined in text lines
and table cells. Nothing else in that path departs from Docling.

For consumers that split runs, `--pdf-spacing docling` restores spaces
around raised numeric runs between letters. The rule is geometric. It does
not replace literal strings elsewhere in the document.

Subscripts follow the native spelling with the runs joined. For example,
the identifiers often written `t_LOW` and `C_IN` appear as `tLOW` and
`CIN` when the PDF uses vertical placement alone. This keeps a signal
searchable by the same spelling in its table and diagram. Literal
underscores in the source remain underscores, escaped in Markdown.
Raised digits in a bus name yield `I2C`. Raised powers such as `2^5`
use an explicit caret to distinguish them from a two-digit number.

## TMP102 page 4, section 5.1

The raw header `MIN MAX` is a single column. The source has separate
headings at x 437.18 and 482.44, ending at x 451.84 and 500.21.
The numeric right edges repeat within 0.02 pt of those two positions.
Docmill preserves the separate columns. A dash below denotes a blank.

| Row y | Raw combined entry | PDF minimum | PDF maximum | Unit |
|---:|---|---:|---:|---|
| 134.25 | 4 | — | 4 | V |
| 148.19 | -0.5 4 | -0.5 | 4 | V |
| 162.14–179.75 | ((V+) + 0.3) and ≤ 4 | — | ((V+) + 0.3) and ≤ 4 | V |
| 185.69 | -55 150 | -55 | 150 | °C |
| 199.64 | 150 | — | 150 | °C |
| 213.60 | -60 150 | -60 | 150 | °C |

The extra column changes numeric indices. Use column names where possible.
For exact legacy indexing, `docmill convert saved.json --from docling-json
--image-export-mode placeholder -o out` uses the original graph, including
its merged cells. This requires an existing Docling export. There is no
PDF-only emulation of the upstream model's table mistakes.

## TMP102 page 5, section 5.5

The second accuracy row in Docling has a blank unit. The PDF places
`°C` at x 530.51 and y 151.72, midway between conditions starting at
y 144.75 and 158.70. Both rows share that unit and the accuracy label.
The lower condition spans -40°C through 125°C, with typical ±1 and
maximum ±3. Docmill repeats the shared label and unit in the second row.
The same saved-graph option preserves the original blank.

## Searchable PDF figure text

Docling's Markdown exporter omits the text children of pictures. By
default, docmill places joined native labels below the image placeholder
or link. A quoted line represents a spatial row, or a panel when repeated
supply and return positions identify separate devices. Middle dots separate
labels. The JSON uses ordinary `TextItem` children with `label: "text"`,
a parent reference to the `PictureItem`, and PDF page, bounding box and
character span in `prov`. Each label box encloses the contributing runs,
with coordinates in points from the bottom left. The namespaced optional
`meta.docmill__label_rows` lists the number of labels per displayed row.
Captions and footnotes retain their own references. Repeated bits at
different positions stay distinct.

`--strict-docling` and `Options::strict_docling` suppress those extra
children, label lines and index labels. They leave captions and images
intact. The switch controls this difference only. Upstream JSON graphs
without the extension replay with their original figure behavior.

Representative checks include ADS1115 page 6 (two occurrences of
`tHDSTA`), TMP102 page 13 (address and data bits in wire order) and
RP2040 page 435 (restart annotations and bus labels). ADS1115 pages 1
and 12 also contain Type 3 bitmap glyphs for ΔΣ. An unmapped mask can
be matched against a Unicode-mapped outline in the same PDF. The
normalized overlap must reach 0.8 and exceed the next distinct character
by more than 0.10. Visually equivalent unit glyphs share a candidate.
The mask orientation follows the text transform, including reflections.
Uncertain symbols can still be absent.

## Panels, pinouts and register fields

Separately captioned plots in a shared frame have separate image crops
and label sequences. Each plot keeps its axes, including rotated names
and tick values. ADS1115 page 7 is one example. A note between a plot
and its caption can remain a footnote of the figure.

When pin numbers form a consecutive sequence and every number has a
distinct aligned name, the number and name are adjacent in reading
order. This includes the rotated names on the top and bottom of the
60-pin and 80-pin packages on RP2350 pages 16 and 17. Both the number
and the name retain their own boxes.

Register drawings with a numbered bit grid can carry more information
as tables. On ADS1115 pages 24, 25 and 27 the field boundaries determine
which bits share a field name and access value. The table keeps the
original figure caption. Dimension drawings without a data grid remain
pictures, including the keyed drawings on TPS22916 pages 22 and 24.

## Numeric signs, formulae and continued tables

Native extraction preserves U+2212 minus and the en and em dashes used
by some publishers. Raised exponents use a caret when supported by glyph
position or ink bounds. Native stacked fractions with a matching fraction
bar use a slash. RP2350 pages 22 and 823 exercise both cases. The same
approach keeps the plotted scale on ADS1115 page 23 and the displayed
thermal equation on TPS22916 page 20 in text. Expressions have a
plain-text rendering with no symbolic evaluation.

A table continued on a page without a printed header keeps exactly the
rows that page prints, as in Docling: the first data row stays a data row
and the preceding page's header is not repeated. Table fragments remain on
their own pages. Resolved spanning cells may repeat across
covered positions, including the register-bit label on TMP102 page 16.
The grid on ADS1115 page 42 includes the last populated band even where
the bottom border is split into segments.
