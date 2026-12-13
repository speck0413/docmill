# Round 5 evaluation

## Datasheet correctness

I reviewed the 25 supplied page images and their `pdf-text-layer.txt`
files. I also used word boxes from `pdftotext -bbox` on those same pages to
check row and column placement independently of the Rust parser. I
compared both saved blind outputs per page using the supplied key, both
builds of the merged round 4 commit `2d03de4`, and both 0.2.0 builds
run on the five complete original PDFs. This is a non-blind check on
known regression pages. No results are extrapolated to the rest of a book.

### Same criteria before and after

The independent inventory contains **2,422 populated cells in 29 tables**
and **948 technical labels in 33 diagrams**. A label counts as clean
only when present as one reading unit under the correct figure in
Markdown. The split column counts additional labels recoverable from
adjacent fragments in that figure. Other labels include unattached,
wrong, reversed and missing text. Each occurrence counts once.

| Markdown | Cells wrong | Missing from table | Clean labels | Split | Other labels | Invented items |
|---|---:|---:|---:|---:|---:|---:|
| Round 3 default | 33 | 10 | 265 | 520 | 163 | 2 |
| Round 3 full | 33 | 10 | 372 | 541 | 35 | 0 |
| Round 4 default | 33 | 10 | 0 | 0 | 948 | 2 |
| Round 4 full | 33 | 10 | 0 | 0 | 948 | 0 |
| 0.2.0 default | 0 | 0 | 948 | 0 | 0 | 0 |
| 0.2.0 full | 0 | 0 | 948 | 0 | 0 | 0 |

Including recoverable splits, the attached totals are 785 and 913 in
round 3, zero in both round 4 builds and 948 in both 0.2.0 builds.
Round 4 retained raw runs in picture JSON but suppressed them in
Markdown. Loose page text does not qualify as attached. Both current
builds passed the same checks on all 25 pages. I also compared the label
sequences with the native JSON children, checked the parent pointer,
page and box centre of every audited label, and verified the bus bits
in wire order in all 12 multi-byte timing diagrams. The figure labels
are deliberately absent in strict mode.

* **Cells.** I counted nonempty printed cells once, including physical
  header tiers and merged spans. I compared text by row and column,
  ignoring whitespace, equivalent micro glyphs and repeated span text.
  I then checked spacing differences separately, including the two
  one-letter timing subscripts. All 47 differences in the default
  build came from joined scripts, punctuation, footnote spacing and
  wrapping after a slash. Signs, symbols and units had to match.
  The two headers recovered from preceding pages get no extra credit.
* **Before.** Of the 33 wrong cells, 22 were data cells interpreted as
  column headers on the two continued GPIO grids. Three were the
  output-logic description and its two merged sublabels. One lost the
  span across two pointer bits, two had split timing symbols and five
  had substituted dashes. The ten missing cells were still in the
  document as a line of prose below the last packaging row. The
  13-column reel table on page 45 included its last row in the saved
  outputs. I checked both packaging pages.
* **Labels.** A complete multi-line annotation, one device block name
  or a legend key with its definition is one label. Each bit, repeated
  signal, value, control marker or individual tolerance field counts.
  I excluded publisher logos, captions, copyright lines, continuation
  ellipses and the note below a bus diagram. I kept separate panels
  under one caption together. I counted a missing or wrongly decoded
  character as a failure even if the other fragments were present.
* **Inventions.** I checked for unsupported text or values and spurious
  structures. The default baseline invented a heading from the end of
  a caption and a data table from a dimension drawing. A genuine legend
  shown as a key/value table is a placement error. Repeated merged
  cells, missing furniture and isolated formatting changes are not
  counted as inventions.

### Independent page inventory

For the round 3 columns, the first number is clean and the second is
split. The two round 4 builds have the same cell counts as round 3 and
zero attached Markdown labels. The last column gives clean labels in
**each** 0.2.0 build. Every populated cell in the inventory matched in
both builds. Neither had any split labels or invented items here.

| Source and PDF page | Cells | Before wrong / missing | Labels | R3 default | R3 full | 0.2.0 clean |
|---|---:|---:|---:|---:|---:|---:|
| TMP102 p. 1 | 6 | 0 / 0 | 39 | 0 / 0 | 30 / 8 | 39 |
| TMP102 p. 5 | 120 | 7 / 0 | 0 | — | — | 0 |
| TMP102 p. 13 | 0 | 0 / 0 | 73 | 49 / 21 | 49 / 21 | 73 |
| TMP102 p. 16 | 30 | 1 / 0 | 8 | 2 / 6 | 2 / 6 | 8 |
| TMP102 p. 17 | 96 | 0 / 0 | 0 | — | — | 0 |
| ADS1115 p. 1 | 22 | 1 / 0 | 45 | 22 / 6 | 34 / 8 | 45 |
| ADS1115 p. 6 | 93 | 2 / 0 | 17 | 6 / 11 | 6 / 11 | 17 |
| ADS1115 p. 12 | 0 | 0 / 0 | 45 | 36 / 6 | 35 / 6 | 45 |
| ADS1115 p. 42 | 300 | 0 / 10 | 0 | — | — | 0 |
| ADS1115 p. 45 | 208 | 0 / 0 | 27 | 0 / 0 | 19 / 1 | 27 |
| TPS22916 p. 1 | 34 | 0 / 0 | 13 | 0 / 0 | 9 / 4 | 13 |
| TPS22916 p. 17 | 48 | 0 / 0 | 0 | — | — | 0 |
| TPS22916 p. 22 | 143 | 0 / 0 | 27 | 0 / 0 | 17 / 2 | 27 |
| TPS22916 p. 24 | 0 | 0 / 0 | 32 | 0 / 0 | 28 / 4 | 32 |
| TPS22916 p. 27 | 210 | 0 / 0 | 0 | — | — | 0 |
| RP2040 p. 14 | 213 | 0 / 0 | 0 | — | — | 0 |
| RP2040 p. 232 | 287 | 0 / 0 | 0 | — | — | 0 |
| RP2040 p. 435 | 0 | 0 / 0 | 193 | 36 / 157 | 36 / 157 | 193 |
| RP2040 p. 436 | 0 | 0 / 0 | 198 | 40 / 158 | 40 / 158 | 198 |
| RP2040 p. 567 | 34 | 0 / 0 | 7 | 7 / 0 | 7 / 0 | 7 |
| RP2350 p. 19 | 282 | 10 / 0 | 0 | — | — | 0 |
| RP2350 p. 22 | 12 | 0 / 0 | 10 | 8 / 0 | 8 / 0 | 10 |
| RP2350 p. 542 | 284 | 12 / 0 | 0 | — | — | 0 |
| RP2350 p. 823 | 0 | 0 / 0 | 21 | 21 / 0 | 14 / 0 | 21 |
| RP2350 p. 902 | 0 | 0 / 0 | 193 | 38 / 155 | 38 / 155 | 193 |

### Published blind results on the same pages

The original round 3 audit reported the following figures using its own
denominators of 2,387 cells, 972 labels and 34 figure regions, including
a logo with no technical labels. Its table counts sometimes exclude the
header and it treated a legend as a table. Its label units and treatment
of loose text also differ from the complete, attached units above.
The published present and garbled counts are reproduced as given and
are not an additive partition.

| Converter | Wrong | Missing | Labels present | Split or garbled | Invented |
|---|---:|---:|---:|---:|---:|
| Docling | 7 | 10 | 6 | — | 2 |
| Round 3 default | 13 | 0 | 529 | 442 | 2 |
| Round 3 full | 23 | 0 | 532 | 442 | 0 |

Here is how the two inventories reconcile. Counting all header tiers
adds 45 cells across TMP102 page 1, ADS1115 pages 1 and 45, TPS22916
page 27 and RP2040 pages 232 and 567. Moving the ten entries of the
dimension legend on ADS1115 page 45 out of the table count leaves
2,387 + 45 − 10 = 2,422.

For labels, the two inventories agree on 18 pages. On the remaining
seven the changes are −2 and −4 on TMP102 pages 1 and 13, −1, −12 and
−4 on ADS1115 pages 1, 12 and 45, and −5 and +4 on TPS22916 pages 22
and 24. For example, the blind inventory counts the caption on ADS1115
page 1 and splits several block names into words on page 12. I count
each of the five complete key/definition pairs once in each dimension
legend, and count each field of a geometric tolerance separately. The
net change is −24 labels.

The audit tests use the original books when present and keep only
short regression expectations in the repository. The page images,
layer transcriptions, raw comparison exports and scoring notes are
external. Run the executable checks with
`cargo test --release --offline --locked -p docmill --test audit`,
then repeat with `--features full` and the offline models configured.

### What the count does not cover

The figures retain native text and its position. Arrows, overbars,
unencoded geometric tolerancing symbols and electrical connectivity
can still require looking at the picture. An example is the package
outline on TPS22916 page 24. The source also prints two identical
start markers on one receiver diagram, which the converter preserves.
The formula checks cover native symbols, two stacked fractions and
raised powers, without attempting general mathematical interpretation.
The reviewed negative temperatures use an en dash or ASCII hyphen in
the text layer. A generated PDF with an explicit U+2212 mapping tests
that character separately.

### Additional checks outside the score

I checked the numbered figure captions across all three TI PDFs.
All 113 source numbers have a same-page owner in each build. There
are 107 pictures and six register grids represented as tables. This
checks ownership, not the full contents of every drawing. The checks
include 61 plots on 12 pages where several charts share one frame.
Tests sample axis names, scale values, notes, register bits and the
rotated names on the 60-pin and 80-pin RP2350 packages. Some drawings
are entirely images. Those keep a crop but have no native labels to
extract. Publisher addresses and copyright lines can also occur
inside a picture.

## Python consumer

I ran both release binaries on all 32 originals with `--to json` and
the CLI's default embedded images. The supplied read-only Python
environment had `docling_core` 2.110.0. I used its interpreter with
`-B` and installed nothing. [The checker](scripts/check-docling-json.py)
loads each file with `DoclingDocument.load_from_json`, calls
`export_to_markdown()` and resolves the PDF picture children. It checks
their type, parent, nonempty text, page, character range, positive box
and agreement with the label row lengths. The two label columns count
child items in the **whole document**, including repeats. They are a
schema and ingestion check, separate from the audited sample.

| Input | Default | Full | Default labels | Full labels |
|---|---|---|---:|---:|
| enterprise_bom_and_limits.xlsx | PASS | PASS | 0 | 0 |
| platform_rev3_master_spec.docx | PASS | PASS | 0 | 0 |
| platform_rev3_qual_deck.pptx | PASS | PASS | 0 | 0 |
| class.multipleiterator.html | PASS | PASS | 0 | 0 |
| class.sessionidinterface.html | PASS | PASS | 0 | 0 |
| directoryiterator.getfilename.html | PASS | PASS | 0 | 0 |
| eio.examples.html | PASS | PASS | 0 | 0 |
| function.cubrid-load-from-glo.html | PASS | PASS | 0 | 0 |
| function.db2-autocommit.html | PASS | PASS | 0 | 0 |
| function.fann-train.html | PASS | PASS | 0 | 0 |
| function.ldap-search.html | PASS | PASS | 0 | 0 |
| function.msg-send.html | PASS | PASS | 0 | 0 |
| function.pg-select.html | PASS | PASS | 0 | 0 |
| function.ps-stringwidth.html | PASS | PASS | 0 | 0 |
| function.spl-autoload-functions.html | PASS | PASS | 0 | 0 |
| function.trader-cdlclosingmarubozu.html | PASS | PASS | 0 | 0 |
| gearmanjob.workload.html | PASS | PASS | 0 | 0 |
| language.error-handling.throwable.html | PASS | PASS | 0 | 0 |
| language.operators.execution.html | PASS | PASS | 0 | 0 |
| misc.setup.html | PASS | PASS | 0 | 0 |
| parentiterator.rewind.html | PASS | PASS | 0 | 0 |
| pharfileinfo.destruct.html | PASS | PASS | 0 | 0 |
| security.database.connection.html | PASS | PASS | 0 | 0 |
| solrcollapsefunction.setnullpolicy.html | PASS | PASS | 0 | 0 |
| swoole-http-client.close.html | PASS | PASS | 0 | 0 |
| v8js.examples.html | PASS | PASS | 0 | 0 |
| yaf-controller-abstract.forward.html | PASS | PASS | 0 | 0 |
| rp2040-datasheet.pdf | PASS | PASS | 2,414 | 2,423 |
| rp2350-datasheet.pdf | PASS | PASS | 2,651 | 2,781 |
| ads1115.pdf | PASS | PASS | 1,537 | 1,541 |
| tmp102.pdf | PASS | PASS | 617 | 637 |
| tps22916.pdf | PASS | PASS | 1,009 | 972 |
| **All files** | **32/32** | **32/32** | **8,228** | **8,354** |

Each Python export was nonempty. The stock Python Markdown exporter
skips picture children. Use `ref.resolve(doc)` on `picture.children`
for retrieval, as in the [Python example](README.md#python-ingester).
Docmill's own Markdown carries the labels below the image.

I separately linked the README Rust sample against the default library.
On ADS1115 it reported progress through 57 pages, wrote 66 referenced
PNGs and produced a 2,544-line compact export with page markers. Its
index matched the original SHA-256 and line count. The README Python
sample resolved all 1,537 picture text items in that referenced JSON.

To repeat the check, preserve the source directory hierarchy under
an output directory for each build. Then use a Python environment
with `docling_core` already available.

```sh
python -B scripts/check-docling-json.py --expect-count 32 out/default
python -B scripts/check-docling-json.py --expect-count 32 out/full
```

## Agent index and malformed inputs

Both builds check the 32 originals under three image modes, two
page-marker settings and two table styles. That gives **384 exports
per build**. The test slices the rendered Markdown at each recorded
line range, checks headings, tables, headers, figure links and label
lines and compares per-page contents with markers on and off. Additional
tests cover disk output, duplicate text, literal markup, JSON
replay, strict mode, and the [schema example](INDEX.md). The SHA-256
covers the complete input.

I also exercised the default CLI directly on all 384 combinations
in temporary output directories, including absolute paths to PNGs.
I checked 36,504 table ranges, 5,652 figure ranges and 76,524 headings
across those exports. In 339 comparisons to a separate run without
`--index`, the Markdown files were byte-identical. These include all
non-PDF combinations and each PDF's three image modes with markers and
compact tables enabled. Ten additional full CLI pairs across two PDFs
and three non-PDF files also matched. I checked the index on all 32
upstream JSON replays in both standard placeholder mode and compact
placeholder mode with page markers.

The mutation test uses five cuts and four byte corruptions per file
plus a damaged content stream for the first page of each PDF.
That is 293 corpus cases per build, plus generated samples. Each file
runs in a subprocess with a 45-second release limit for all its cases
(180 seconds in debug). Arbitrary mutations use a four-page cap.
The separate page test exercises PDF commands beyond that early guard.
These checks provide bounded regression coverage. They cannot guarantee
resource usage or decoder behavior on arbitrary uploads.

## Compatibility with the pinned Docling exports

The comparison uses the raw export set pinned by [VERSIONS.json](VERSIONS.json).
It uses Docling 2.157.0 and docling-core 2.110.0 with CPU inference, accurate
tables, no OCR and picture generation at scale 2. The scores below use all
32 originals and 2,105 PDF pages. No postprocessed Markdown is scored.

### Exact Markdown for non-PDF inputs

Both Rust builds gave the same counts. Each comparison includes whitespace
and the end of the file. There are no picture assets in these 27 reference
exports. The tests also check the decoded dimensions of referenced pictures
when present.

| Input | Referenced | Placeholder |
|---|---:|---:|
| DOCX | 1/1 | 1/1 |
| PPTX | 1/1 | 1/1 |
| XLSX | 1/1 | 1/1 |
| HTML | 24/24 | 24/24 |
| CSV | No inputs | No inputs |
| Markdown | No inputs | No inputs |
| **Total** | **27/27** | **27/27** |

CSV and Markdown have synthetic coverage only. All three Office JSON files
also matched as parsed values, ignoring object key order and whitespace.

**Serializer isolation.** Given the upstream JSON, Rust reproduced 32/32
placeholder and 32/32 referenced Markdown files. The referenced test reuses
the original output directory prefix, decodes the embedded PNGs and checks
the generated pixel hashes, filenames and dimensions. That test isolates
serialization from extraction. It does not measure recovery of PDF pixels.

### PDF extraction from original bytes

| Build | PDF | Lines % | Text % | Order % | Tables | Cells % | Position % | Figures | Same page |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Default | rp2040-datasheet.pdf | 69.80 | 98.26 | 97.98 | 836/870 | 96.10 | 91.33 | 170/177 | 169 |
| Full | rp2040-datasheet.pdf | 66.66 | 98.26 | 98.05 | 840/870 | 96.04 | 91.45 | 180/177 | 175 |
| Default | rp2350-datasheet.pdf | 70.83 | 98.90 | 98.75 | 2107/2212 | 95.84 | 88.70 | 157/163 | 155 |
| Full | rp2350-datasheet.pdf | 65.40 | 98.92 | 98.81 | 2139/2212 | 96.13 | 89.79 | 164/163 | 159 |
| Default | ads1115.pdf | 37.31 | 89.04 | 89.23 | 35/37 | 90.94 | 87.99 | 66/106 | 54 |
| Full | ads1115.pdf | 42.27 | 89.59 | 90.03 | 36/37 | 91.91 | 88.99 | 109/106 | 97 |
| Default | tmp102.pdf | 46.28 | 91.78 | 91.54 | 29/33 | 86.42 | 82.67 | 27/62 | 23 |
| Full | tmp102.pdf | 52.47 | 92.34 | 91.37 | 30/33 | 88.94 | 85.06 | 62/62 | 58 |
| Default | tps22916.pdf | 34.30 | 80.41 | 80.44 | 18/18 | 83.11 | 75.66 | 51/61 | 30 |
| Full | tps22916.pdf | 36.83 | 81.18 | 81.95 | 18/18 | 86.09 | 78.94 | 79/61 | 58 |

Counts give generated / reference. Percentages are Dice scores, twice the
matched count divided by the sum of both counts. Repeated items count with
multiplicity. Only the order metric requires a common subsequence.

* Lines compare exact nonempty lines in placeholder Markdown, including
  padding, image comments and separators. Blank lines are excluded.
* Text compares adjacent alphanumeric word pairs after parsing GFM, NFKC
  normalization and lowercasing. Order uses token LCS within corresponding
  pages, pooled by document. Both use internal page markers from provenance.
  Neither checks punctuation, magnitude, sign or units reliably.
* Tables and figures count parsed pipe tables and image placeholders. Cells
  compare whole nonempty cell strings after whitespace and case normalization.
  Position additionally requires matching page, table ordinal on the page,
  row and column. An extra or missed table can shift subsequent matches.
* Same page sums the smaller figure count per page. It does not verify the
  identity or boundaries of crops. Default uses geometric margin and drawing
  detection. Full uses Heron at 448 and TableFormer fast for unresolved grids.

The PDF scores measure similarity to a converter that usually omits
diagram text. Emitting labels and keeping signed values can lower
similarity even on pages where the recovered information matches
the original. The exact-line score is particularly sensitive to
table widths and headings. See [DEVIATIONS.md](DEVIATIONS.md) for
specific verified differences. The remaining PDF mismatches include
real errors and require review against the original pages.

### Effect of omitting figure text

I repeated the raw comparison after calling `remove_figure_labels()`
on each saved PDF graph. This isolates the difference controlled by
`--strict-docling`. Every picture kept its ID, page and caption.
Heading, table and figure counts stayed the same. Each picture
occupied one Markdown line and the index contained no figure labels.
For all five PDFs I also compared the default build's direct strict
JSON export with that replay. Placeholder Markdown matched byte for
byte and all five strict files loaded and re-exported in Python.

| PDF | Default text % | Strict text % | Full text % | Full strict text % |
|---|---:|---:|---:|---:|
| rp2040-datasheet.pdf | 98.26 | 99.34 | 98.26 | 99.34 |
| rp2350-datasheet.pdf | 98.90 | 99.36 | 98.92 | 99.39 |
| ads1115.pdf | 89.04 | 95.73 | 89.59 | 96.42 |
| tmp102.pdf | 91.78 | 96.51 | 92.34 | 97.33 |
| tps22916.pdf | 80.41 | 89.50 | 81.18 | 90.92 |

The higher strict scores here reflect the absence of label text in
the reference Markdown. For example, the 17 printed timing labels on
ADS1115 page 6 are all available under the default image placeholder.
Strict Markdown omits all 17.

## Attachment size

The raw placeholder exports total 8,827,033 UTF-8 bytes. The optional compact
setting removes table padding and shortens separator rows. The counts below
use no page markers.

| Build | Standard bytes | Compact bytes | Compact reduction vs raw |
|---|---:|---:|---:|
| Default | 8,644,039 | 5,632,998 | 36.18% |
| Full | 8,638,768 | 5,642,021 | 36.08% |

These are byte counts. No owner harness, tokenizer or answer set was supplied.
The byte reduction includes extraction differences and does not establish a
reduction in agent tokens.

## Seconds per file

One Linux x86-64 native release run per build on the reference machine.
Each timer includes file reading, extraction, PNG encoding, building the
document graph and rendering placeholder Markdown. Scoring, compact rendering
and disk writes are excluded. The first PDF includes lazy model initialization.
Full used the default page worker cap of 12 and RAYON_NUM_THREADS=1.
Docling times come directly from TIMES.json. Zeros reflect its precision.
Timing scopes can differ. No per-file process startup is included for Rust.

| File | Default | Full | Docling |
|---|---:|---:|---:|
| enterprise_bom_and_limits.xlsx | 0.079504 | 0.076964 | 1.27 |
| platform_rev3_master_spec.docx | 0.002837 | 0.002840 | 0.04 |
| platform_rev3_qual_deck.pptx | 0.004962 | 0.004859 | 0.12 |
| class.multipleiterator.html | 0.000802 | 0.000813 | 0.01 |
| class.sessionidinterface.html | 0.000231 | 0.000229 | 0.00 |
| directoryiterator.getfilename.html | 0.000284 | 0.000286 | 0.01 |
| eio.examples.html | 0.000576 | 0.000562 | 0.01 |
| function.cubrid-load-from-glo.html | 0.000370 | 0.000367 | 0.01 |
| function.db2-autocommit.html | 0.000461 | 0.000460 | 0.01 |
| function.fann-train.html | 0.000313 | 0.000312 | 0.01 |
| function.ldap-search.html | 0.000771 | 0.000766 | 0.01 |
| function.msg-send.html | 0.000586 | 0.000586 | 0.01 |
| function.pg-select.html | 0.000686 | 0.000693 | 0.01 |
| function.ps-stringwidth.html | 0.000301 | 0.000300 | 0.01 |
| function.spl-autoload-functions.html | 0.000230 | 0.000226 | 0.00 |
| function.trader-cdlclosingmarubozu.html | 0.000249 | 0.000248 | 0.00 |
| gearmanjob.workload.html | 0.000198 | 0.000202 | 0.00 |
| language.error-handling.throwable.html | 0.000549 | 0.000550 | 0.01 |
| language.operators.execution.html | 0.000263 | 0.000258 | 0.00 |
| misc.setup.html | 0.000133 | 0.000132 | 0.01 |
| parentiterator.rewind.html | 0.000173 | 0.000173 | 0.00 |
| pharfileinfo.destruct.html | 0.000154 | 0.000150 | 0.01 |
| security.database.connection.html | 0.000125 | 0.000122 | 0.00 |
| solrcollapsefunction.setnullpolicy.html | 0.000183 | 0.000182 | 0.00 |
| swoole-http-client.close.html | 0.000156 | 0.000155 | 0.00 |
| v8js.examples.html | 0.000161 | 0.000164 | 0.00 |
| yaf-controller-abstract.forward.html | 0.000527 | 0.000524 | 0.01 |
| rp2040-datasheet.pdf | 1.726096 | 44.536915 | 1250.89 |
| rp2350-datasheet.pdf | 2.712600 | 104.839146 | 2809.78 |
| ads1115.pdf | 0.465282 | 4.289147 | 79.02 |
| tmp102.pdf | 0.219194 | 2.699058 | 72.09 |
| tps22916.pdf | 0.242203 | 2.467263 | 44.17 |
| **All files** | **5.46** | **158.92** | **4,257.52** |

## Reproduce

Run from the repository root with the offline crates and full checkpoints
available. The two reports contain one build each.

```sh
cargo run --release --offline --locked -p docmill-cli -- eval ../REFERENCE -o default.md
export DOCMILL_MODELS="$(cd ../MODELS && pwd)"
RAYON_NUM_THREADS=1 cargo run --release --offline --locked -p docmill-cli --features full -- eval ../REFERENCE -o full.md
```
