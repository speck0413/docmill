# Round 3 corpus evaluation

| Set | Build | Text % | Ordered % | Headings | Tables | Figures | Lists | Cells % | Position % | Same page | Seconds |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| PDF | Default | 94.41 | 93.60 | 8494/8890 | 3039/3170 | 397/405 | 4363/4351 | 90.32 | 77.86 | 370 | 8.17 |
| PDF | Full | 95.76 | 95.69 | 9242/8890 | 3063/3170 | 405/405 | 4446/4351 | 92.61 | 85.87 | 396 | 326.97 |
| All | Default | 98.91 | 98.84 | 8730/9126 | 3056/3187 | 397/405 | 4717/4704 | 96.28 | 91.48 | 370 | 8.23 |
| All | Full | 99.12 | 99.17 | 9478/9126 | 3080/3187 | 405/405 | 4800/4704 | 97.16 | 94.57 | 396 | 327.03 |

Percentages in the summary are unweighted means over documents with a
score. Counts and times are sums. Counts show generated/reference. Text
is multiset Dice overlap of adjacent normalized word pairs. Ordered uses
the longest common subsequence of alphanumeric tokens independently on
each matching page, after NFKC and lowercasing. Twice the sum of LCS
lengths divided by both documents’ total token count gives the score.
Unmatched pages contribute no matches. Unpaginated files use one sequence.
The Cells metric compares nonempty whole-cell strings with multiplicity. Position also
requires the same page, table ordinal on that page, row and column. A dash
means no cells on either side. Same page sums the smaller picture count
on each page, an upper bound on actual visual matches.

Scores measure agreement with Docling on a development corpus. Reference
tables sometimes combine MIN and MAX, flatten two header lines, or place
a label only once across a span. A mismatch can reflect a clearer split
in docmill, or a genuine extraction error.

## Runtime and size

Measurements use the static Linux musl CLI on a Ryzen AI MAX+ 395. Both
builds converted all 32 files. The five PDFs have 2,105 pages. Full used
12 page workers and `RAYON_NUM_THREADS=1`. No model directory was passed
at runtime. Per-file time covers file loading, conversion and in-memory
PNG encoding. The first PDF includes lazy initialization. Serialization,
evaluation and output writes are outside those timers. Total wall time for
the evaluation command including scoring was 0:13.84 for default and
5:32.49 for full (minutes and seconds). Peak process RSS was 174 MiB
and 1,148 MiB, respectively. Other CPU work, including an overlapping
round-2 benchmark, shared this machine. These are single runs.

Round 2 reported 6.87 s and 565.39 s across all files. This run took
8.23 s and 327.03 s. PDF throughput went from 3.24 to
3.88 ms/page for default and from 268.57 to
155.33 ms/page for full. For single-page latency,
we extracted TMP102 page 5 with pdfseparate, then alternated three fresh
CLI processes per build on that one-page PDF. Median full conversion,
including startup and output, went from 1.95 s to 1.18 s. This page has
a ruled table. A crop requiring TableFormer incurs additional latency.

The rebuilt round-2 full binary took 664.03 s for conversion on this
shared host and peaked at 2,191 MiB RSS, compared with 1,148 MiB for
round 3. The runs overlapped for part of their duration, so these are
indicative measurements. The input and output documents are resident
in addition to model and worker memory.

Binary sizes in bytes

| Static release | Round 2 default | Round 3 default | Round 2 full | Round 3 full |
|---|---:|---:|---:|---:|
| Linux x86-64 musl | 15,839,016 | 15,881,920 | 190,224,688 | 335,813,864 |
| Windows x86-64 MSVC | 11,820,032 | 11,850,752 | 185,730,560 | 331,335,168 |

## Choosing TableFormer

Both variants used the same ten manually bounded TMP102 tables on seven
pages. Reference dimensions are those of the exported Markdown, including
its flattened headers. Raw grid agreement precedes native token matching.
The last accuracy column counts reference cells with identical text after
whitespace normalization at the same row and column. Rejected crops earn
zero. Geometry was disabled for this comparison. Production keeps recovered
ruled grids and runs TableFormer on unresolved regions.

| Variant | Added checkpoint bytes | Matching dimensions | Accepted | Exact positions recalled | Mean ms/crop |
|---|---:|---:|---:|---:|---:|
| Fast | 145,453,276 | 5/10 | 8/10 | 138/425 | 791 |
| Accurate | 212,758,388 | 5/10 | 9/10 | 135/425 | 919 |

Fast saves 67,305,112 bytes and had lower mean latency with similar recall.
The sample is small and heavily weighted toward specifications. Neither
checkpoint reliably reconstructed the complex page 5 grid. The crop
timer uses the native Linux release test build and includes crop extraction,
normalization, OTSL decoding and any remaining lazy initialization. It
excludes rendering and token matching. Repeat with DOCMILL_MODELS and
DOCMILL_CORPUS set as in README, varying DOCMILL_TABLEFORMER between
`fast` and `accurate` at build time.

```sh
RAYON_NUM_THREADS=1 cargo test --offline --locked --release --features full --lib compare_crops -- --nocapture --test-threads=1
```

The original four-row fixture also ran through the upstream Python model
offline. The two Rust variants each agreed with their reference on all
16 emitted structure tags before EOS. The first cell’s four normalized box
coordinates differed by less than 0.000001. The first class logit agreed
within 0.00001. These checks isolate the model from page localization.

## Default by document

| File | Text % | Ordered % | Headings | Tables | Figures | Lists | Cells % | Position % | Same page | ms | ms/page |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| enterprise_bom_and_limits.xlsx | 100.00 | 100.00 | 0/0 | 3/3 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 32.44 | 10.81 |
| platform_rev3_master_spec.docx | 100.00 | 100.00 | 81/81 | 8/8 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 5.03 | 5.03 |
| platform_rev3_qual_deck.pptx | 100.00 | 100.00 | 50/50 | 0/0 | 0/0 | 200/200 | — | — | 0 | 4.33 | 0.09 |
| class.multipleiterator.html | 94.39 | 96.04 | 6/6 | 1/1 | 0/0 | 20/20 | 100.00 | 100.00 | 0 | 1.45 | 1.45 |
| class.sessionidinterface.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.46 | 0.46 |
| directoryiterator.getfilename.html | 100.00 | 100.00 | 6/6 | 0/0 | 0/0 | 4/4 | — | — | 0 | 0.52 | 0.52 |
| eio.examples.html | 100.00 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 1.43 | 1.43 |
| function.cubrid-load-from-glo.html | 100.00 | 100.00 | 7/7 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.76 | 0.76 |
| function.db2-autocommit.html | 98.73 | 99.02 | 6/6 | 0/0 | 0/0 | 10/9 | — | — | 0 | 0.97 | 0.97 |
| function.fann-train.html | 100.00 | 100.00 | 5/5 | 0/0 | 0/0 | 10/10 | — | — | 0 | 0.59 | 0.59 |
| function.ldap-search.html | 100.00 | 100.00 | 6/6 | 1/1 | 0/0 | 22/22 | 100.00 | 100.00 | 0 | 1.43 | 1.43 |
| function.msg-send.html | 100.00 | 100.00 | 6/6 | 1/1 | 0/0 | 16/16 | 100.00 | 100.00 | 0 | 1.00 | 1.00 |
| function.pg-select.html | 100.00 | 100.00 | 7/7 | 1/1 | 0/0 | 11/11 | 100.00 | 100.00 | 0 | 1.11 | 1.11 |
| function.ps-stringwidth.html | 100.00 | 100.00 | 5/5 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.64 | 0.64 |
| function.spl-autoload-functions.html | 100.00 | 100.00 | 5/5 | 1/1 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 0.47 | 0.47 |
| function.trader-cdlclosingmarubozu.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 8/8 | — | — | 0 | 0.50 | 0.50 |
| gearmanjob.workload.html | 100.00 | 100.00 | 5/5 | 0/0 | 0/0 | 2/2 | — | — | 0 | 0.41 | 0.41 |
| language.error-handling.throwable.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 13/13 | — | — | 0 | 1.09 | 1.09 |
| language.operators.execution.html | 100.00 | 100.00 | 3/3 | 1/1 | 0/0 | 4/4 | 100.00 | 100.00 | 0 | 0.63 | 0.63 |
| misc.setup.html | 100.00 | 100.00 | 2/2 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.39 | 0.39 |
| parentiterator.rewind.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.44 | 0.44 |
| pharfileinfo.destruct.html | 100.00 | 100.00 | 3/3 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.39 | 0.39 |
| security.database.connection.html | 100.00 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.34 | 0.34 |
| solrcollapsefunction.setnullpolicy.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.46 | 0.46 |
| swoole-http-client.close.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.41 | 0.41 |
| v8js.examples.html | 100.00 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.47 | 0.47 |
| yaf-controller-abstract.forward.html | 100.00 | 100.00 | 6/6 | 0/0 | 0/0 | 13/13 | — | — | 0 | 1.06 | 1.06 |
| rp2040-datasheet.pdf | 99.01 | 98.71 | 2605/2617 | 836/870 | 170/164 | 1229/1273 | 96.25 | 91.46 | 160 | 2972.07 | 4.83 |
| rp2350-datasheet.pdf | 98.99 | 98.96 | 5622/5978 | 2107/2212 | 157/151 | 2903/2892 | 96.39 | 89.86 | 146 | 3847.55 | 2.81 |
| ads1115.pdf | 93.03 | 90.89 | 113/126 | 43/37 | 39/45 | 106/94 | 88.71 | 75.27 | 33 | 638.14 | 11.20 |
| tmp102.pdf | 94.24 | 92.38 | 77/97 | 32/33 | 13/22 | 80/53 | 85.67 | 68.28 | 13 | 337.08 | 10.21 |
| tps22916.pdf | 86.78 | 87.04 | 77/72 | 21/18 | 18/23 | 45/39 | 84.56 | 64.43 | 18 | 373.41 | 12.88 |

## Full by document

| File | Text % | Ordered % | Headings | Tables | Figures | Lists | Cells % | Position % | Same page | ms | ms/page |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| enterprise_bom_and_limits.xlsx | 100.00 | 100.00 | 0/0 | 3/3 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 35.42 | 11.81 |
| platform_rev3_master_spec.docx | 100.00 | 100.00 | 81/81 | 8/8 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 4.37 | 4.37 |
| platform_rev3_qual_deck.pptx | 100.00 | 100.00 | 50/50 | 0/0 | 0/0 | 200/200 | — | — | 0 | 3.98 | 0.08 |
| class.multipleiterator.html | 94.39 | 96.04 | 6/6 | 1/1 | 0/0 | 20/20 | 100.00 | 100.00 | 0 | 1.16 | 1.16 |
| class.sessionidinterface.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.45 | 0.45 |
| directoryiterator.getfilename.html | 100.00 | 100.00 | 6/6 | 0/0 | 0/0 | 4/4 | — | — | 0 | 0.56 | 0.56 |
| eio.examples.html | 100.00 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 1.44 | 1.44 |
| function.cubrid-load-from-glo.html | 100.00 | 100.00 | 7/7 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.68 | 0.68 |
| function.db2-autocommit.html | 98.73 | 99.02 | 6/6 | 0/0 | 0/0 | 10/9 | — | — | 0 | 0.88 | 0.88 |
| function.fann-train.html | 100.00 | 100.00 | 5/5 | 0/0 | 0/0 | 10/10 | — | — | 0 | 0.60 | 0.60 |
| function.ldap-search.html | 100.00 | 100.00 | 6/6 | 1/1 | 0/0 | 22/22 | 100.00 | 100.00 | 0 | 1.29 | 1.29 |
| function.msg-send.html | 100.00 | 100.00 | 6/6 | 1/1 | 0/0 | 16/16 | 100.00 | 100.00 | 0 | 0.99 | 0.99 |
| function.pg-select.html | 100.00 | 100.00 | 7/7 | 1/1 | 0/0 | 11/11 | 100.00 | 100.00 | 0 | 1.01 | 1.01 |
| function.ps-stringwidth.html | 100.00 | 100.00 | 5/5 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.55 | 0.55 |
| function.spl-autoload-functions.html | 100.00 | 100.00 | 5/5 | 1/1 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 0.38 | 0.38 |
| function.trader-cdlclosingmarubozu.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 8/8 | — | — | 0 | 0.49 | 0.49 |
| gearmanjob.workload.html | 100.00 | 100.00 | 5/5 | 0/0 | 0/0 | 2/2 | — | — | 0 | 0.37 | 0.37 |
| language.error-handling.throwable.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 13/13 | — | — | 0 | 0.88 | 0.88 |
| language.operators.execution.html | 100.00 | 100.00 | 3/3 | 1/1 | 0/0 | 4/4 | 100.00 | 100.00 | 0 | 0.50 | 0.50 |
| misc.setup.html | 100.00 | 100.00 | 2/2 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.33 | 0.33 |
| parentiterator.rewind.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.41 | 0.41 |
| pharfileinfo.destruct.html | 100.00 | 100.00 | 3/3 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.28 | 0.28 |
| security.database.connection.html | 100.00 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.25 | 0.25 |
| solrcollapsefunction.setnullpolicy.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.38 | 0.38 |
| swoole-http-client.close.html | 100.00 | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.43 | 0.43 |
| v8js.examples.html | 100.00 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.48 | 0.48 |
| yaf-controller-abstract.forward.html | 100.00 | 100.00 | 6/6 | 0/0 | 0/0 | 13/13 | — | — | 0 | 1.23 | 1.23 |
| rp2040-datasheet.pdf | 99.11 | 98.87 | 2782/2617 | 840/870 | 163/164 | 1239/1273 | 96.19 | 91.58 | 162 | 105120.61 | 170.93 |
| rp2350-datasheet.pdf | 99.19 | 99.08 | 6191/5978 | 2139/2212 | 148/151 | 2968/2892 | 96.68 | 91.01 | 145 | 204617.53 | 149.25 |
| ads1115.pdf | 95.42 | 95.93 | 113/126 | 36/37 | 47/45 | 116/94 | 91.92 | 89.01 | 44 | 7753.83 | 136.03 |
| tmp102.pdf | 96.70 | 95.67 | 89/97 | 30/33 | 23/22 | 83/53 | 89.58 | 76.22 | 22 | 5241.44 | 158.83 |
| tps22916.pdf | 88.36 | 88.92 | 67/72 | 18/18 | 24/23 | 40/39 | 88.70 | 81.55 | 23 | 4233.98 | 146.00 |
