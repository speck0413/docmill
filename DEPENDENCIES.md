# Offline dependencies

The following inventory comes from `cargo metadata --offline --locked --all-features --format-version 1`.
It includes all registry packages in the resolved graph, including build,
procedural macro and target-specific dependencies. License expressions are the
published Cargo values. The workspace packages are MIT.
The full build embeds Heron, one TableFormer checkpoint and the two PP-OCRv6 OCR models. The default build embeds no model weights.
See NOTICE for the upstream port attribution.

Direct uses

* thiserror defines typed host errors. anyhow propagates contextual parser errors.
* lopdf parses objects, streams, encodings and PDF operations. encoding_rs
  supplies fallback Windows-1252 decoding.
* zip with Rust deflate and roxmltree read Office parts. csv reads delimited records.
* scraper and ego-tree provide HTML parsing and traversal for Markdown input.
  pulldown-cmark parses Markdown in the library and in the evaluator. HTML input
  follows Docling's own reader: markup5ever supplies the HTML5 named
  references, and fancy-regex (with regex-automata, regex-syntax, aho-corasick,
  bit-set and bit-vec) runs Docling's code-language patterns, which use
  lookahead.
* fax handles Group 4 scans. image decodes raster formats and writes PNG. base64 reads inline data URLs.
* unicode-normalization decodes styled mathematical letters and provides NFKC for the evaluator.
* serde derives the agent index schema. serde_json represents DoclingDocument
  nodes, writes JSON exports and reads reference metadata.
* sha2 hashes inputs and raw image pixels and verifies extracted originals.
* docmill-library uses miniz_oxide 0.9.1 for independently bounded raw
  DEFLATE blocks and crc32fast for checksummed records, links and inverted
  lists. unicode-normalization folds engineering text, serde and serde_json
  encode metadata, and thiserror defines library errors. The CLI uses
  base64 for JSON original bytes. The library tests generate a small PDF
  with lopdf. All are already in the locked offline graph.

* hayro renders PDFs with vello_cpu, including vector paths, embedded
  bitmaps and glyphs. hayro-font includes PDFium/Foxit fonts and hayro-cmap
  includes Adobe CMaps under BSD-style terms reproduced in NOTICE. The
  PDF reader uses hayro-cmap for ToUnicode and skrifa for embedded
  TrueType glyph bounds and outlines. ab_glyph_rasterizer rasterizes
  those outlines to compare unmapped Type 3 glyphs within one PDF.
  The interpreter's compact ICC profiles are CC0-1.0.
* full enables candle-core and candle-nn for CPU tensors, layer normalization,
  activations and attention. gemm enables runtime dispatch for x86-v4 in
  Candle's Rust matrix backend. rayon distributes pages across CPU workers.
  sha2 verifies the checkpoints at build time. No CUDA, Metal, native BLAS
  or Python runtime is linked.
* rten runs the OCR models (ONNX) on the CPU in pure Rust, with
  rten-tensor for their inputs and outputs. It is in both builds: the
  default build loads the models from DOCMILL_MODELS at run time when
  present. rten lists wasm-bindgen for WebAssembly targets only. rayon,
  already in rten's graph, recognizes several pages or pictures at once.
* PP-OCRv6 small text detection and recognition (PaddleOCR, converted to
  ONNX by RapidOCR) are Apache-2.0. See NOTICE. The full build embeds them.
* docling-project/docling-layout-heron is Apache-2.0. See NOTICE for
  attribution and SHA-256. docling-project/docling-models TableFormer (fast
  or accurate) is CDLA-Permissive-2.0. See LICENSE-CDLA. Inference and
  reading order follow the MIT-licensed Docling and docling-ibm-models
  implementations. All checkpoint files stay outside source control.

Default features are disabled for lopdf, zip, image, scraper and pulldown-cmark.
The only links key belongs to rayon-core, which uses it to prevent duplicate
Rust thread pool runtimes. Platform bindings including libc and windows-link
expose OS interfaces. Review the license inventory on updates, including
the MPL-2.0 CSS dependencies.

| Package | Version | License |
|---|---|---|
| ab_glyph_rasterizer | 0.1.10 | Apache-2.0 |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| aes | 0.9.4 | MIT OR Apache-2.0 |
| aho-corasick | 1.1.5 | Unlicense OR MIT |
| alloc-no-stdlib | 2.0.4 | BSD-3-Clause |
| alloc-stdlib | 0.2.4 | BSD-3-Clause |
| allocator-api2 | 0.2.22 | MIT OR Apache-2.0 |
| anyhow | 1.0.105 | MIT OR Apache-2.0 |
| arbitrary | 1.5.0 | MIT OR Apache-2.0 |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 |
| autocfg | 1.5.1 | Apache-2.0 OR MIT |
| base64 | 0.22.1 | MIT OR Apache-2.0 |
| bit-set | 0.8.0 | Apache-2.0 OR MIT |
| bit-vec | 0.8.0 | Apache-2.0 OR MIT |
| bitflags | 2.13.2 | MIT OR Apache-2.0 |
| block-buffer | 0.12.2 | MIT OR Apache-2.0 |
| block-padding | 0.4.2 | MIT OR Apache-2.0 |
| brotli | 8.0.4 | BSD-3-Clause AND MIT |
| brotli-decompressor | 5.0.3 | BSD-3-Clause/MIT |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT |
| byteorder | 1.5.1 | Unlicense OR MIT |
| byteorder-lite | 0.1.0 | Unlicense OR MIT |
| candle-core | 0.9.2 | MIT OR Apache-2.0 |
| candle-nn | 0.9.2 | MIT OR Apache-2.0 |
| cbc | 0.2.1 | MIT OR Apache-2.0 |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 |
| cipher | 0.5.2 | MIT OR Apache-2.0 |
| color | 0.3.3 | Apache-2.0 OR MIT |
| color_quant | 1.1.0 | MIT |
| const-oid | 0.10.3 | Apache-2.0 OR MIT |
| core_detect | 1.0.0 | MIT/Apache-2.0 |
| cpubits | 0.1.1 | MIT OR Apache-2.0 |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 |
| crunchy | 0.2.4 | MIT |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 |
| cssparser | 0.34.0 | MPL-2.0 |
| cssparser-macros | 0.6.1 | MPL-2.0 |
| csv | 1.4.0 | Unlicense/MIT |
| csv-core | 0.1.13 | Unlicense/MIT |
| derive_arbitrary | 1.5.0 | MIT OR Apache-2.0 |
| derive_more | 0.99.20 | MIT |
| digest | 0.11.3 | MIT OR Apache-2.0 |
| dtoa | 1.0.11 | MIT OR Apache-2.0 |
| dtoa-short | 0.3.5 | MPL-2.0 |
| dyn-stack | 0.13.2 | MIT |
| dyn-stack-macros | 0.1.3 | MIT |
| ecb | 0.2.1 | MIT OR Apache-2.0 |
| ego-tree | 0.10.0 | ISC |
| either | 1.19.0 | MIT OR Apache-2.0 |
| encoding_rs | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| enum-as-inner | 0.6.1 | MIT/Apache-2.0 |
| equivalent | 1.0.3 | Apache-2.0 OR MIT |
| euclid | 0.22.14 | MIT OR Apache-2.0 |
| fancy-regex | 0.20.2 | MIT |
| fastrand | 2.5.0 | Apache-2.0 OR MIT |
| fax | 0.2.7 | MIT |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 |
| fearless_simd | 1.3.0 | Apache-2.0 OR MIT |
| fearless_simd_macros | 0.1.0 | Apache-2.0 OR MIT |
| flate2 | 1.1.11 | MIT OR Apache-2.0 |
| float8 | 0.6.1 | MIT |
| foldhash | 0.2.0 | Zlib |
| font-types | 0.12.7 | MIT OR Apache-2.0 |
| futf | 0.1.5 | MIT / Apache-2.0 |
| fxhash | 0.2.1 | Apache-2.0/MIT |
| gemm | 0.19.0 | MIT |
| gemm-c32 | 0.19.0 | MIT |
| gemm-c64 | 0.19.0 | MIT |
| gemm-common | 0.19.0 | MIT |
| gemm-f16 | 0.19.0 | MIT |
| gemm-f32 | 0.19.0 | MIT |
| gemm-f64 | 0.19.0 | MIT |
| getrandom | 0.3.4 | MIT OR Apache-2.0 |
| getrandom | 0.4.4 | MIT OR Apache-2.0 |
| gif | 0.14.2 | MIT OR Apache-2.0 |
| glifo | 0.5.0 | Apache-2.0 OR MIT |
| guillotiere | 0.7.0 | MIT/Apache-2.0 |
| half | 2.7.1 | MIT OR Apache-2.0 |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 |
| hayro | 0.10.0 | Apache-2.0 OR MIT |
| hayro-ccitt | 0.6.0 | Apache-2.0 OR MIT |
| hayro-cmap | 0.1.2 | Apache-2.0 OR MIT |
| hayro-font | 0.6.0 | Apache-2.0 OR MIT |
| hayro-interpret | 0.10.0 | Apache-2.0 OR MIT |
| hayro-jbig2 | 0.5.0 | Apache-2.0 OR MIT |
| hayro-jpeg2000 | 0.6.0 | Apache-2.0 OR MIT |
| hayro-postscript | 0.2.0 | Apache-2.0 OR MIT |
| hayro-syntax | 0.10.0 | Apache-2.0 OR MIT |
| heck | 0.5.0 | MIT OR Apache-2.0 |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 |
| html5ever | 0.29.1 | MIT OR Apache-2.0 |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 |
| image | 0.25.10 | MIT OR Apache-2.0 |
| image-webp | 0.2.5 | MIT OR Apache-2.0 |
| indexmap | 2.15.0 | Apache-2.0 OR MIT |
| inout | 0.2.6 | MIT OR Apache-2.0 |
| itoa | 1.0.19 | MIT OR Apache-2.0 |
| kurbo | 0.13.1 | Apache-2.0 OR MIT |
| libc | 0.2.191 | MIT OR Apache-2.0 |
| libm | 0.2.16 | MIT |
| linebender_resource_handle | 0.1.1 | Apache-2.0 OR MIT |
| lock_api | 0.4.14 | MIT OR Apache-2.0 |
| log | 0.4.35 | MIT OR Apache-2.0 |
| lopdf | 0.47.0 | MIT |
| mac | 0.1.1 | MIT/Apache-2.0 |
| markup5ever | 0.14.1 | MIT OR Apache-2.0 |
| match_token | 0.1.0 | MIT OR Apache-2.0 |
| md-5 | 0.11.0 | MIT OR Apache-2.0 |
| memchr | 2.8.4 | Unlicense OR MIT |
| memmap2 | 0.9.12 | MIT OR Apache-2.0 |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| moxcms | 0.8.2 | BSD-3-Clause OR Apache-2.0 |
| multiversion_no_op | 1.0.0 | Apache-2.0 OR MIT |
| new_debug_unreachable | 1.0.6 | MIT |
| nom | 8.0.0 | MIT |
| num-complex | 0.4.6 | MIT OR Apache-2.0 |
| num-traits | 0.2.19 | MIT OR Apache-2.0 |
| num_cpus | 1.17.0 | MIT OR Apache-2.0 |
| once_cell | 1.21.4 | MIT OR Apache-2.0 |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 |
| paste | 1.0.15 | MIT OR Apache-2.0 |
| peniko | 0.6.1 | Apache-2.0 OR MIT |
| phf | 0.11.3 | MIT |
| phf | 0.13.1 | MIT |
| phf_codegen | 0.11.3 | MIT |
| phf_generator | 0.11.3 | MIT |
| phf_generator | 0.13.1 | MIT |
| phf_macros | 0.11.3 | MIT |
| phf_macros | 0.13.1 | MIT |
| phf_shared | 0.11.3 | MIT |
| phf_shared | 0.13.1 | MIT |
| pic-scale | 0.7.16 | BSD-3-Clause OR Apache-2.0 |
| png | 0.18.1 | MIT OR Apache-2.0 |
| polycool | 0.4.0 | MIT OR Apache-2.0 |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 |
| precomputed-hash | 0.1.1 | MIT |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 |
| pulldown-cmark | 0.13.6 | MIT |
| pulldown-cmark-escape | 0.11.0 | MIT |
| pulp | 0.22.3 | MIT |
| pulp-wasm-simd-flag | 0.1.1 | MIT |
| pxfm | 0.2.1 | BSD-3-Clause OR Apache-2.0 |
| quick-error | 2.0.1 | MIT/Apache-2.0 |
| quote | 1.0.47 | MIT OR Apache-2.0 |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| rand | 0.10.4 | MIT OR Apache-2.0 |
| rand | 0.8.8 | MIT OR Apache-2.0 |
| rand | 0.9.5 | MIT OR Apache-2.0 |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 |
| rand_core | 0.10.1 | MIT OR Apache-2.0 |
| rand_core | 0.6.4 | MIT OR Apache-2.0 |
| rand_core | 0.9.5 | MIT OR Apache-2.0 |
| rand_distr | 0.5.1 | MIT OR Apache-2.0 |
| rangemap | 1.9.0 | MIT/Apache-2.0 |
| raw-cpuid | 11.6.0 | MIT |
| rayon | 1.12.0 | MIT OR Apache-2.0 |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 |
| read-fonts | 0.46.0 | MIT OR Apache-2.0 |
| read-fonts | 0.47.0 | MIT OR Apache-2.0 |
| reborrow | 0.5.5 | MIT |
| redox_syscall | 0.5.18 | MIT |
| regex-automata | 0.4.19 | MIT OR Apache-2.0 |
| regex-syntax | 0.8.12 | MIT OR Apache-2.0 |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 |
| rten | 0.24.0 | MIT OR Apache-2.0 |
| rten-base | 0.24.0 | MIT OR Apache-2.0 |
| rten-gemm | 0.24.0 | MIT OR Apache-2.0 |
| rten-onnx | 0.24.0 | MIT OR Apache-2.0 |
| rten-shape-inference | 0.24.0 | MIT OR Apache-2.0 |
| rten-simd | 0.24.0 | MIT OR Apache-2.0 |
| rten-tensor | 0.24.0 | MIT OR Apache-2.0 |
| rten-vecmath | 0.24.0 | MIT OR Apache-2.0 |
| rustc-hash | 2.1.4 | Apache-2.0 OR MIT |
| rustversion | 1.0.23 | MIT OR Apache-2.0 |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 |
| safetensors | 0.7.0 | Apache-2.0 |
| same-file | 1.0.6 | Unlicense/MIT |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 |
| scraper | 0.22.0 | ISC |
| selectors | 0.26.0 | MPL-2.0 |
| seq-macro | 0.3.6 | MIT OR Apache-2.0 |
| serde | 1.0.230 | MIT OR Apache-2.0 |
| serde_core | 1.0.230 | MIT OR Apache-2.0 |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 |
| serde_json | 1.0.157 | MIT OR Apache-2.0 |
| servo_arc | 0.4.3 | MIT OR Apache-2.0 |
| sha2 | 0.11.3 | MIT OR Apache-2.0 |
| simd-adler32 | 0.3.10 | MIT |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 |
| siphasher | 1.0.5 | MIT OR Apache-2.0 |
| skrifa | 0.49.0 | MIT OR Apache-2.0 |
| skrifa | 0.50.0 | MIT OR Apache-2.0 |
| smallvec | 1.16.6 | MIT OR Apache-2.0 |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 |
| string_cache | 0.8.9 | MIT OR Apache-2.0 |
| string_cache_codegen | 0.5.4 | MIT OR Apache-2.0 |
| stringprep | 0.1.5 | MIT/Apache-2.0 |
| syn | 2.0.119 | MIT OR Apache-2.0 |
| syn | 3.0.10 | MIT OR Apache-2.0 |
| synstructure | 0.14.0 | MIT |
| sysctl | 0.6.0 | MIT |
| tendril | 0.4.3 | MIT/Apache-2.0 |
| thiserror | 1.0.69 | MIT OR Apache-2.0 |
| thiserror | 2.0.21 | MIT OR Apache-2.0 |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 |
| tiff | 0.11.3 | MIT |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT |
| typed-path | 0.12.4 | MIT OR Apache-2.0 |
| typeid | 1.0.3 | MIT OR Apache-2.0 |
| typenum | 1.20.1 | MIT OR Apache-2.0 |
| unicase | 2.10.0 | MIT OR Apache-2.0 |
| unicode-bidi | 0.3.18 | MIT OR Apache-2.0 |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-properties | 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| utf-8 | 0.7.6 | MIT OR Apache-2.0 |
| vello_common | 0.4.0 | Apache-2.0 OR MIT |
| vello_cpu | 0.4.0 | Apache-2.0 OR MIT |
| version_check | 0.9.5 | MIT/Apache-2.0 |
| walkdir | 2.5.1 | Unlicense/MIT |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 |
| weezl | 0.1.12 | MIT OR Apache-2.0 |
| weezl | 0.2.1 | MIT OR Apache-2.0 |
| winapi-util | 0.1.11 | Unlicense OR MIT |
| windows-link | 0.2.1 | MIT OR Apache-2.0 |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| yoke | 0.8.4 | Unicode-3.0 |
| yoke-derive | 0.8.4 | Unicode-3.0 |
| zerocopy | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerocopy-derive | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerofrom | 0.1.8 | Unicode-3.0 |
| zerofrom-derive | 0.1.8 | Unicode-3.0 |
| zip | 2.6.1 | MIT |
| zip | 7.4.0 | MIT |
| zlib-rs | 0.6.9 | Zlib |
| zmij | 1.0.23 | MIT |
| zopfli | 0.8.4 | Apache-2.0 |
| zune-core | 0.5.4 | MIT OR Apache-2.0 OR Zlib |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib |
