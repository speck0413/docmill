# Round 4 · raw Docling comparison

The target is the unmodified export set pinned by [VERSIONS.json](VERSIONS.json).
It uses Docling 2.157.0 and docling-core 2.110.0 with CPU inference, accurate
tables, no OCR and picture generation at scale 2. The scores below use all
32 originals and 2,105 PDF pages. No postprocessed Markdown is scored.

## Exact Markdown from the original input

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

## PDF extraction from original bytes

| Build | PDF | Lines % | Text % | Order % | Tables | Cells % | Position % | Figures | Same page |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Default | rp2040-datasheet.pdf | 77.58 | 99.27 | 98.96 | 836/870 | 96.25 | 91.46 | 170/177 | 169 |
| Full | rp2040-datasheet.pdf | 75.15 | 99.36 | 99.10 | 840/870 | 96.19 | 91.58 | 180/177 | 175 |
| Default | rp2350-datasheet.pdf | 79.03 | 99.21 | 99.16 | 2107/2212 | 96.39 | 89.86 | 157/163 | 155 |
| Full | rp2350-datasheet.pdf | 74.14 | 99.43 | 99.30 | 2139/2212 | 96.68 | 91.01 | 164/163 | 159 |
| Default | ads1115.pdf | 50.34 | 92.03 | 92.03 | 43/37 | 88.71 | 75.27 | 39/106 | 39 |
| Full | ads1115.pdf | 68.30 | 96.10 | 96.63 | 36/37 | 91.92 | 89.01 | 105/106 | 105 |
| Default | tmp102.pdf | 53.83 | 94.08 | 93.64 | 32/33 | 85.67 | 68.28 | 13/62 | 13 |
| Full | tmp102.pdf | 70.32 | 97.67 | 96.73 | 30/33 | 89.58 | 76.22 | 61/62 | 61 |
| Default | tps22916.pdf | 52.02 | 87.27 | 87.02 | 21/18 | 84.56 | 64.43 | 18/61 | 18 |
| Full | tps22916.pdf | 68.43 | 92.57 | 92.02 | 18/18 | 88.70 | 81.55 | 60/61 | 60 |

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

See [DEVIATIONS.md](DEVIATIONS.md) for verified exceptions. Agreement with
another extractor is insufficient to establish question-answer accuracy.

## Attachment size

The raw placeholder exports total 8,827,033 UTF-8 bytes. The optional compact
setting removes table padding and shortens separator rows. The counts below
use no page markers.

| Build | Standard bytes | Compact bytes | Compact reduction vs raw |
|---|---:|---:|---:|
| Default | 8,551,037 | 5,553,761 | 37.08% |
| Full | 8,545,260 | 5,548,365 | 37.14% |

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
| enterprise_bom_and_limits.xlsx | 0.080915 | 0.086829 | 1.27 |
| platform_rev3_master_spec.docx | 0.002804 | 0.003032 | 0.04 |
| platform_rev3_qual_deck.pptx | 0.004823 | 0.005565 | 0.12 |
| class.multipleiterator.html | 0.000846 | 0.000885 | 0.01 |
| class.sessionidinterface.html | 0.000237 | 0.000302 | 0.00 |
| directoryiterator.getfilename.html | 0.000287 | 0.000298 | 0.01 |
| eio.examples.html | 0.000580 | 0.000584 | 0.01 |
| function.cubrid-load-from-glo.html | 0.000365 | 0.000398 | 0.01 |
| function.db2-autocommit.html | 0.000470 | 0.000493 | 0.01 |
| function.fann-train.html | 0.000313 | 0.000312 | 0.01 |
| function.ldap-search.html | 0.000773 | 0.000817 | 0.01 |
| function.msg-send.html | 0.000591 | 0.000600 | 0.01 |
| function.pg-select.html | 0.000698 | 0.000731 | 0.01 |
| function.ps-stringwidth.html | 0.000309 | 0.000301 | 0.01 |
| function.spl-autoload-functions.html | 0.000227 | 0.000281 | 0.00 |
| function.trader-cdlclosingmarubozu.html | 0.000258 | 0.000263 | 0.00 |
| gearmanjob.workload.html | 0.000197 | 0.000204 | 0.00 |
| language.error-handling.throwable.html | 0.000563 | 0.000550 | 0.01 |
| language.operators.execution.html | 0.000261 | 0.000311 | 0.00 |
| misc.setup.html | 0.000141 | 0.000141 | 0.01 |
| parentiterator.rewind.html | 0.000175 | 0.000180 | 0.00 |
| pharfileinfo.destruct.html | 0.000152 | 0.000150 | 0.01 |
| security.database.connection.html | 0.000126 | 0.000123 | 0.00 |
| solrcollapsefunction.setnullpolicy.html | 0.000189 | 0.000182 | 0.00 |
| swoole-http-client.close.html | 0.000161 | 0.000241 | 0.00 |
| v8js.examples.html | 0.000160 | 0.000180 | 0.00 |
| yaf-controller-abstract.forward.html | 0.000537 | 0.000566 | 0.01 |
| rp2040-datasheet.pdf | 2.109264 | 44.088965 | 1250.89 |
| rp2350-datasheet.pdf | 3.332958 | 100.193164 | 2809.78 |
| ads1115.pdf | 0.503846 | 4.818325 | 79.02 |
| tmp102.pdf | 0.203315 | 2.907152 | 72.09 |
| tps22916.pdf | 0.260324 | 2.698533 | 44.17 |
| **All files** | **6.51** | **154.81** | **4,257.52** |

## Reproduce

Run from the repository root with the offline crates and full checkpoints
available. The two reports contain one build each.

```sh
cargo run --release --offline --locked -p docmill-cli -- eval ../REFERENCE -o default.md
export DOCMILL_MODELS="$(cd ../MODELS && pwd)"
RAYON_NUM_THREADS=1 cargo run --release --offline --locked -p docmill-cli --features full -- eval ../REFERENCE -o full.md
```
