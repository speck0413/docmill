# Round 2 corpus evaluation

Both CPU builds converted all 32 inputs. The five PDFs contain 2,105 pages.
The HTML and Office readers are shared. Percentages below are means over
documents with a score. Counts and elapsed times are sums.

| Set | Build | Text % | Headings | Tables | Figures | Lists | Cells % | Position % | Same page | Seconds |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| PDF | Default | 94.06 | 8470/8890 | 3039/3170 | 397/405 | 4387/4351 | 86.03 | 64.15 | 370 | 6.83 |
| PDF | Full | 95.52 | 8909/8890 | 3031/3170 | 412/405 | 4521/4351 | 87.83 | 69.34 | 403 | 565.34 |
| All | Default | 98.86 | 8706/9126 | 3056/3187 | 397/405 | 4741/4704 | 94.63 | 86.21 | 370 | 6.87 |
| All | Full | 99.08 | 9145/9126 | 3048/3187 | 412/405 | 4875/4704 | 95.32 | 88.21 | 403 | 565.39 |

| Release | Default bytes | Full bytes |
|---|---:|---:|
| x86-64 Linux musl | 15,839,016 | 190,224,688 |
| x86-64 Windows MSVC | 11,820,032 | 185,730,560 |

Times include file loading, page interpretation, layout and in-memory PNG
encoding. They exclude Markdown serialization, scoring and output writes.
These are single wall-clock measurements on a Ryzen AI MAX+ 395 running
x86-64 Linux musl release binaries, with other jobs on the machine. Full
uses up to 12 page workers with RAYON_NUM_THREADS=1 and includes one-time
model initialization on the first PDF. Per-page time is document time
divided by page count, so it measures throughput. Absolute timings vary.

The two sets of columns below use the same reference Markdown. Text is Dice
overlap of normalized adjacent word pairs including searchable figure text.
Cells compares nonempty whole cell strings with multiplicity. Position
additionally requires the same page, table ordinal, row and column. A dash
means neither has cells. Counts show generated / reference. Same page sums
the smaller image count per page. It is an upper bound on matches and
cannot establish that two images depict the same region.

## Per document

| File | Default Text % | Default Headings | Default Tables | Default Figures | Default Lists | Default Cells % | Default Position % | Default Same page | Default ms | Default ms/page | Full Text % | Full Headings | Full Tables | Full Figures | Full Lists | Full Cells % | Full Position % | Full Same page | Full ms | Full ms/page |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| enterprise_bom_and_limits.xlsx | 100.00 | 0/0 | 3/3 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 31.12 | 10.37 | 100.00 | 0/0 | 3/3 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 33.71 | 11.24 |
| platform_rev3_master_spec.docx | 100.00 | 81/81 | 8/8 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 3.27 | 3.27 | 100.00 | 81/81 | 8/8 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 4.40 | 4.40 |
| platform_rev3_qual_deck.pptx | 100.00 | 50/50 | 0/0 | 0/0 | 200/200 | — | — | 0 | 2.67 | 0.05 | 100.00 | 50/50 | 0/0 | 0/0 | 200/200 | — | — | 0 | 3.62 | 0.07 |
| class.multipleiterator.html | 94.39 | 6/6 | 1/1 | 0/0 | 20/20 | 100.00 | 100.00 | 0 | 0.89 | 0.89 | 94.39 | 6/6 | 1/1 | 0/0 | 20/20 | 100.00 | 100.00 | 0 | 1.03 | 1.03 |
| class.sessionidinterface.html | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.30 | 0.30 | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.45 | 0.45 |
| directoryiterator.getfilename.html | 100.00 | 6/6 | 0/0 | 0/0 | 4/4 | — | — | 0 | 0.40 | 0.40 | 100.00 | 6/6 | 0/0 | 0/0 | 4/4 | — | — | 0 | 0.49 | 0.49 |
| eio.examples.html | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 1.11 | 1.11 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 1.30 | 1.30 |
| function.cubrid-load-from-glo.html | 100.00 | 7/7 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.50 | 0.50 | 100.00 | 7/7 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.57 | 0.57 |
| function.db2-autocommit.html | 98.73 | 6/6 | 0/0 | 0/0 | 10/9 | — | — | 0 | 0.69 | 0.69 | 98.73 | 6/6 | 0/0 | 0/0 | 10/9 | — | — | 0 | 0.79 | 0.79 |
| function.fann-train.html | 100.00 | 5/5 | 0/0 | 0/0 | 10/10 | — | — | 0 | 0.39 | 0.39 | 100.00 | 5/5 | 0/0 | 0/0 | 10/10 | — | — | 0 | 0.47 | 0.47 |
| function.ldap-search.html | 100.00 | 6/6 | 1/1 | 0/0 | 22/22 | 100.00 | 100.00 | 0 | 0.94 | 0.94 | 100.00 | 6/6 | 1/1 | 0/0 | 22/22 | 100.00 | 100.00 | 0 | 1.11 | 1.11 |
| function.msg-send.html | 100.00 | 6/6 | 1/1 | 0/0 | 16/16 | 100.00 | 100.00 | 0 | 0.67 | 0.67 | 100.00 | 6/6 | 1/1 | 0/0 | 16/16 | 100.00 | 100.00 | 0 | 0.78 | 0.78 |
| function.pg-select.html | 100.00 | 7/7 | 1/1 | 0/0 | 11/11 | 100.00 | 100.00 | 0 | 0.77 | 0.77 | 100.00 | 7/7 | 1/1 | 0/0 | 11/11 | 100.00 | 100.00 | 0 | 0.87 | 0.87 |
| function.ps-stringwidth.html | 100.00 | 5/5 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.39 | 0.39 | 100.00 | 5/5 | 0/0 | 0/0 | 9/9 | — | — | 0 | 0.44 | 0.44 |
| function.spl-autoload-functions.html | 100.00 | 5/5 | 1/1 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 0.30 | 0.30 | 100.00 | 5/5 | 1/1 | 0/0 | 0/0 | 100.00 | 100.00 | 0 | 0.40 | 0.40 |
| function.trader-cdlclosingmarubozu.html | 100.00 | 4/4 | 0/0 | 0/0 | 8/8 | — | — | 0 | 0.35 | 0.35 | 100.00 | 4/4 | 0/0 | 0/0 | 8/8 | — | — | 0 | 0.41 | 0.41 |
| gearmanjob.workload.html | 100.00 | 5/5 | 0/0 | 0/0 | 2/2 | — | — | 0 | 0.28 | 0.28 | 100.00 | 5/5 | 0/0 | 0/0 | 2/2 | — | — | 0 | 0.32 | 0.32 |
| language.error-handling.throwable.html | 100.00 | 4/4 | 0/0 | 0/0 | 13/13 | — | — | 0 | 0.77 | 0.77 | 100.00 | 4/4 | 0/0 | 0/0 | 13/13 | — | — | 0 | 0.81 | 0.81 |
| language.operators.execution.html | 100.00 | 3/3 | 1/1 | 0/0 | 4/4 | 100.00 | 100.00 | 0 | 0.36 | 0.36 | 100.00 | 3/3 | 1/1 | 0/0 | 4/4 | 100.00 | 100.00 | 0 | 0.42 | 0.42 |
| misc.setup.html | 100.00 | 2/2 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.20 | 0.20 | 100.00 | 2/2 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.26 | 0.26 |
| parentiterator.rewind.html | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.27 | 0.27 | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.33 | 0.33 |
| pharfileinfo.destruct.html | 100.00 | 3/3 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.24 | 0.24 | 100.00 | 3/3 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.28 | 0.28 |
| security.database.connection.html | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.20 | 0.20 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.24 | 0.24 |
| solrcollapsefunction.setnullpolicy.html | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.28 | 0.28 | 100.00 | 4/4 | 0/0 | 0/0 | 1/1 | — | — | 0 | 0.35 | 0.35 |
| swoole-http-client.close.html | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.26 | 0.26 | 100.00 | 4/4 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.33 | 0.33 |
| v8js.examples.html | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.27 | 0.27 | 100.00 | 1/1 | 0/0 | 0/0 | 0/0 | — | — | 0 | 0.32 | 0.32 |
| yaf-controller-abstract.forward.html | 100.00 | 6/6 | 0/0 | 0/0 | 13/13 | — | — | 0 | 0.68 | 0.68 | 100.00 | 6/6 | 0/0 | 0/0 | 13/13 | — | — | 0 | 0.82 | 0.82 |
| rp2040-datasheet.pdf | 98.97 | 2596/2617 | 837/870 | 170/164 | 1226/1273 | 96.03 | 89.38 | 160 | 2269.94 | 3.69 | 99.01 | 2636/2617 | 834/870 | 164/164 | 1283/1273 | 96.08 | 89.95 | 163 | 159890.92 | 259.99 |
| rp2350-datasheet.pdf | 99.03 | 5606/5978 | 2107/2212 | 157/151 | 2930/2892 | 96.13 | 89.07 | 146 | 3530.92 | 2.58 | 99.21 | 5973/5978 | 2108/2212 | 153/151 | 2994/2892 | 96.38 | 89.98 | 150 | 350836.27 | 255.90 |
| ads1115.pdf | 92.62 | 115/126 | 41/37 | 39/45 | 106/94 | 87.40 | 64.80 | 33 | 528.00 | 9.26 | 95.18 | 132/126 | 37/37 | 48/45 | 120/94 | 89.46 | 66.99 | 45 | 20099.18 | 352.62 |
| tmp102.pdf | 93.36 | 75/97 | 31/33 | 13/22 | 80/53 | 72.24 | 43.23 | 13 | 223.84 | 6.78 | 95.75 | 97/97 | 31/33 | 23/22 | 85/53 | 74.89 | 46.52 | 22 | 17283.92 | 523.76 |
| tps22916.pdf | 86.32 | 78/72 | 23/18 | 18/23 | 45/39 | 78.36 | 34.27 | 18 | 273.05 | 9.42 | 88.44 | 71/72 | 21/18 | 24/23 | 39/39 | 82.35 | 53.24 | 23 | 17227.88 | 594.06 |

## Interpretation

Round 1 produced 48/405 PDF figures at 92.43% text, 85.35% cells and
65.18% position overlap. Figure counts can diverge when a grid of plots
becomes one picture in one output and several in the other. A change in
table count can shift later table ordinals. The same corpus was used for
development and evaluation. There is no held-out estimate here.

Reproduce with the two release builds in README.md. Run each executable's
`eval ../REFERENCE/corpus -o <file>` separately and join rows by filename.

## Default crop dimensions

The default converter produced 397 PNGs. On the same page, 346 of the 405
reference images had a one-to-one match within 20% of both reference width
and height. At 10% tolerance there were 338 matches. These are maximum
bipartite matches per page using PNG dimensions at two pixels per point.
This stricter check still cannot detect a shifted crop of the same size.

| PDF | Reference | Same page | Within 20% | Within 10% |
|---|---:|---:|---:|---:|
| RP2040 | 164 | 160 | 157 | 155 |
| RP2350 | 151 | 146 | 144 | 142 |
| ADS1115 | 45 | 33 | 21 | 19 |
| TMP102 | 22 | 13 | 9 | 9 |
| TPS22916 | 23 | 18 | 15 | 13 |

## Detector checks

* On a synthetic 640 × 640 input of black marks on white, the offline
  Transformers reference predicted text at 0.98128647 with normalized
  centre and size (0.46959034, 0.47124153, 0.78725564, 0.79818833).
  The AVX-512 Candle run returned 0.9812866 and (0.4695903, 0.47124153,
  0.7872554, 0.7981883). The regression test checks the class, score
  within 0.001 and each coordinate within 0.0002.
* On ADS1115 page 3, both implementations received the same resized RGB
  buffer from Hayro. All 23 above-threshold predictions matched by class
  and closest score. The largest absolute score difference was 0.0000031,
  and the largest corner difference was 0.000111 PDF points. The check
  used the initial Candle CPU build before enabling AVX-512 dispatch.
  The release regression test checks two table detections and the two
  pinout boxes with a three-point tolerance. The small logo is excluded.
* These comparisons isolate inference. Different PDF rendering and
  bilinear rounding can change inputs, and the region-to-Markdown step
  still differs from Docling. Small pictures under about 100 pixels in
  either dimension at 2× are filtered in learned assembly. The geometric
  fallback keeps small native images. Adjacent captions, graph ordering
  and the distinction between register grids and diagrams need more tests.
