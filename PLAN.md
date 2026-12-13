# docmill conversion plan

## Contract and boundaries

Prism links the docmill crate. The docmill-cli package builds the same code into
one docmill executable. Call `let doc = docmill::convert(path)?;`, then
`doc.to_markdown()` for a string and `doc.assets` for named PNG buffers, or
`doc.write(dir)?` for a Markdown file and adjacent asset directory. Use one
directory per attachment. Page numbers start at one. The corpus convention
`<!-- page: N -->` identifies the following content up to the next marker.
Keep the source identity alongside that number in the harness. Reflowable
inputs have no invented physical page numbers.

docling_core/types/doc/document.py uses a root body, furniture, groups and
references into typed collections of items. Provenance connects an item to
page, box and character span. Start with ordered pages and typed blocks,
list depth, table grids, asset indices, captions and PDF source cells with
font and top-left boxes in points. Keep raw cells even when layout suppresses
furniture. Phase one flattens spans and inline styling for Markdown. Add stable
item IDs, source ranges, cross-page references and independent rich cell
children before supporting other serializers or docrag chunking.

## Source map (Docling 2.157)

document_converter.py selects backends and pipelines by format. In
pipeline/simple_pipeline.py the declarative backend constructs the document.
No page detector is needed. Port the following backend/ paths.

* msword_backend.py walks paragraphs and tables in document order, uses
  styles, outline levels, numbering and run content, and resolves drawings,
  hyperlinks, notes and headers/footers. Read Office ZIP parts and XML
  relationships directly. Distinguish Title from Heading 1. Preserve paragraph
  and table order, nested lists and pictures. Defer equations, notes and
  tracked-change semantics.
* mspowerpoint_backend.py creates slide groups with page provenance, examines
  placeholders and paragraph, text body and master bullet styles, and handles
  shapes, tables, pictures and charts. Follow presentation relationship order,
  recurse groups, infer bullets from placeholders when necessary. Master
  inheritance and chart reconstruction need separate fixtures.
* msexcel_backend.py iterates sheets, finds table regions, maps merged ranges
  and anchored drawings. Read shared and inline strings, cached values and
  separate regions, retaining sheet names on pages. No formula execution.
  csv_backend.py honors separator hints and sniffs dialects before constructing
  a table. Use csv with quoted records and preserve lexical numbers.
* html_backend.py parses a repaired DOM, removes hidden and inert nodes,
  infers furniture before the first eligible heading, and walks inline runs,
  lists including definitions, tables, code, forms and figures. Use scraper
  and local/data images only. md_backend.py walks Markdown tokens including
  GFM tables and embedded HTML. Feed pulldown-cmark's semantic HTML through
  the same walker with furniture inference disabled. Defer math and rendering
  dynamic pages.
* docling_core/transforms/serializer/markdown.py visits body items, emits
  titles at # and section levels plus one (maximum six), escapes HTML and
  underscores outside code, uses four spaces per list level and blank lines
  between blocks. Default captions precede pictures and tables. GitHub tables
  flatten leading header rows, fall back to the first row, replace pipes with
  &#124; and preserve numeric strings with numeric alignment. Referenced images
  use ![Image](path). Page breaks are configurable upstream. Match the supplied
  exports' markers here.

## PDF stages and replacement seams

1. StandardPdfPipeline uses ThreadedDoclingParseDocumentBackend. Its C++
   parser supplies segmented cells, geometry and renderings. The threaded
   pipeline limits in-flight pages, batches stages and releases cached page
   resources. Page preprocessing obtains dimensions, cells and images. Build
   a Rust interpreter over lopdf objects and operators, including inherited
   resources, nested Form matrices, text state, CMaps, CID and simple widths,
   graphic rules and image XObjects. Normalize coordinates once. Process
   sequentially initially. A full Rust page rasterizer for fonts, clipping,
   transparency and vector paths is a prerequisite for visual inference.
   Extracting an image stream alone cannot reproduce a diagram.
2. Optional OCR supplements native cells in bitmap regions. Report empty
   text layers explicitly now. Later evaluate a Rust detector and recognizer
   separately, including language coverage and duplicate suppression.
3. models/stages/layout and layout postprocessing detect labeled boxes,
   filter overlaps, associate cells, retain orphan text and organize nested
   regions. Start with baseline clustering, gaps, gutters, font statistics
   and repeated margins. Later feed detections into the same page coordinates.
4. table_structure crops table regions, combines native words and OCR cells,
   runs TFPredictor.multi_table_predict, validates OTSL structure and matches
   cell boxes to text. Start with rules and repeated column starts. Defer
   spanning and irregular PDF grids to learned structure. Optional form field
   processing can add field items.
5. page_assemble turns clusters into page elements, substitutes table
   predictions, matches hyperlinks and sanitizes lines including conditional
   dehyphenation and ligatures. Then reading_order orders assembled siblings,
   predicts caption and footnote associations and merges, and materializes
   the document. In models/postprocessing/reading_order_rb.py the predictor
   separates page headers and footers, converts regions to bottom-left
   coordinates, builds left/right and up/down adjacency maps, optionally
   widens boxes horizontally within separators, then orders graph heads and
   traverses neighbors. These geometry rules need no neural weights. Start
   with column order, line joining and proximity. Heading hierarchy and
   script position are separate refinements. Code/formula recognition,
   picture classification and descriptions are optional enrichments.

## Later phases and packaging choices

Phase 1 delivers the offline workspace, heuristics, generated tests and
per-file evaluation. Phase 2 should validate glyph boxes and raster output
on generated rotated, multilingual and vector pages, add annotated region
tests and compare layout with and without learned boxes. Phase 3 compares
table structure and OCR, then optimizes streaming, chunk provenance and
cross-target release builds. Keep a model-free baseline throughout.

Use optional candle-core and candle-nn CPU tensors without native BLAS, CUDA
or Metal. Audit the resolved feature tree again before enabling them.
Heron (Apache-2.0, about 172 MB safetensors) needs RGB bilinear resize to
640 square and division by 255 without mean subtraction per preprocessor_config.
Port the ResNet stages, hybrid encoder, six RT-DETRv2 decoder layers including
multiscale deformable sampling in Rust, class scoring and box rescaling.
TableFormer (CDLA-Permissive-2.0, about 145–213 MB depending on variant)
needs a compatible tensor export, 448 square normalized crops per tm_config,
ResNet18, transformer tag decoding and box heads, OTSL span reconstruction
and token matching. Validate intermediate tensors against upstream before
judging Markdown. Weights are absent this round.

Compare no weights, layout alone and both (roughly 317–385 MB additional
full weight storage). Embedding with include_bytes keeps a single artifact.
Versioned local files allow independent updates and optional loading, with
hash and license checks and no runtime fetching. Half precision or 8-bit
storage could roughly halve or quarter FP32 tensor bytes where supported,
with CPU conversion/memory costs and possible losses on small text and tight
cells. Choose only after measuring peak memory, latency, detection recall,
reading order and cell agreement on both target architectures.
