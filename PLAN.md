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
furniture. Markdown flattens spans and inline styling for Markdown. Add stable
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

## Round 2 implementation

The default build uses the geometry pipeline with Hayro rendering on demand
for composite figures. In the full build, the library embeds the verified
Heron checkpoint. The detector sees a one-pixel-per-point page before
resizing to 640 × 640. The picture exporter renders separately at two pixels
per point. The network uses CPU FP32 tensors, folded batch normalization,
three feature scales, a hybrid encoder, 300 proposals and six decoder layers.
See pdf/heron.rs for inference, pdf/post.rs for region arbitration and
pdf/layout/learned.rs for the handoff to text and table extraction.

The binding shipping choices are a model-free default and a self-contained
full executable. DOCMILL_MODELS is only a build input for the latter.
Retain the geometric extractor as an independent baseline and fallback.

## Round 3 implementation

The default build still has no checkpoints. Both builds now reconstruct
stacked headers, infer missing boundaries from repeated stroke endpoints
and aligned labels, and use a reading-order graph. The default graph runs
on grouped text lines within the bands around placed tables and figures.
Full orders semantic clusters and matches captions to neighboring graphics.

Full runs Heron at 448 square with dynamically sized feature maps. The
original 640 path is retained for numerical tests. Convolution input strips
limit temporary storage. A shared page pool controls concurrent inference.
Unresolved table crops use the pinned TableFormer model in
`pdf/tableformer.rs`. See EVAL.md for checkpoint measurements.
The original checklist below also describes work still open, particularly
exact postprocessor parity, source-linked spans and held-out validation.

## TableFormer implementation checklist

1. Freeze reference tests on generated tables with header spans, partial
   borders, empty cells, rotated pages, multiple adjacent tables and numeric
   values with signs. Record both predicted layout boxes and manually checked
   boxes to separate localization and structure errors.
2. Inspect the fast and accurate tensor inventories and tm_config.json.
   Validate the selected safetensors hash in build.rs like Heron and include
   only the chosen variant under full. Keep CDLA-Permissive-2.0 and the
   original attribution with that build. Start with fast for CPU profiling.
3. Follow docling_ibm_models/tableformer/data_management/tf_predictor.py.
   Transform the selected table into the render coordinate system, crop it,
   resize RGB to 448 square without preserving aspect ratio and use the
   supplied per-channel mean and standard deviation. Preserve the inverse
   transform for word matching.
4. Port models/table04_rs/tablemodel04_rs.py in Candle. Test the ResNet18
   output and 28 × 28 features first, then the encoder, autoregressive tag
   decoder with its start/end IDs, attention masks, decoding limits and
   cell box/class heads. Check intermediate tensors and generated tag
   sequences against the upstream implementation on identical synthetic RGB.
5. Reconstruct rows, column spans and row spans using otsl.py. Port
   tf_cell_matcher.py and the matching postprocessor, including overlap
   thresholds and handling of split/empty cells. Assign native tokens once.
   Keep structured spans internally and flatten at the Markdown boundary.
   Fall back to geometry on invalid structure or failed token coverage.
6. Compare both variants on per-page ordered table counts, cell values,
   coordinate and span agreement, time per table, peak memory and added
   bytes on both static targets. Inspect failures on held-out documents
   before selecting a release checkpoint. OCR remains a separate stage.
