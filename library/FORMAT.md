# Docmill library format v2

One collection is one ordinary seekable file. `.dml` is a suggested
extension. An empty collection is exactly 16 bytes. The file contains a
chain of append-only transactions and a copy-on-write document directory.
There is no external index, model, WAL or lock file. An explicitly
referenced original remains a dependency for extraction only.

All integers in the binary structures are **unsigned little-endian**.
Offsets are byte offsets. Byte ranges exclude the end. CRCs use IEEE
CRC-32 as in `crc32fast`, with the check value `cbf43926` for ASCII
`123456789`. In formulas, `||` concatenates encoded bytes. JSON is UTF-8
without a BOM. Unknown JSON members may be ignored. Reject unsupported
file versions. File, converter and [agent index](../INDEX.md) versions
are separate.

Version 2 adds documents stored without their original (`has_original`
below). Everything else is unchanged, so a version 2 reader also reads and
appends to version 1 files. New files start at version 2. A version 1 file
stays version 1 until the first document without an original is added.

## Header, transaction and recovery

| Absolute offset | Size | Field |
|---:|---:|---|
| 0 | 12 | ASCII `DOCMILL-LIB` followed by NUL |
| 12 | 4 | File version, 1 or 2 |

The first transaction starts at `S = 16`. Each transaction occupies
`[S, E)`, where `E` includes the footer. All addresses in this section
are absolute. Document IDs start at one. `H` is the largest ID assigned so
far, including removed IDs. A new collection starts with `H = 0`.

| Offset | Size | Field |
|---|---:|---|
| `S` | 8 | `E`, also the start of the next transaction |
| `S + 8` | 4 | `H` after the change |
| `S + 12` | 4 | CRC of `u64(S) \|\| u64(E) \|\| u32(H)` |
| `S + 16` | variable | On add, embedded bytes if any, document-local data, then the document record. On remove, no document payload. |
| before footer | multiple of 260 | Replacement directory nodes, leaf first, root last |
| `E - 16` | 8 | `S`, the backlink |
| `E - 8` | 4 | CRC of `u64(E) \|\| u64(S)` |
| `E - 4` | 4 | ASCII `CMIT` |

An add advances `H` by one. Removal leaves `H` unchanged. Each transaction
adds or removes one document. An import of several documents is several
transactions.

1. Creation uses exclusive file creation, writes the header, syncs the
   file and, on Unix, syncs the parent directory. Keep this initial header
   intact. A file shorter than the header has no committed state.
2. Prepare the conversion and index outside the lock. Take an exclusive
   OS file lock and recover the latest committed state. Before adding a
   document without an original to a version 1 file, write the single
   byte 2 at offset 12 and sync. One byte cannot tear, and version 2
   describes every version 1 state, so a crash after this sync leaves a
   valid file with the same documents. Truncate and sync
   any abandoned tail. Reserve a zero link, append the payload and directory,
   fill in the 16-byte link at `S`, then call `sync_all`.
3. Check cancellation before publishing. Append the 16-byte footer at
   `E - 16` and call `sync_all` again. A complete valid footer commits the
   change. Recovery requires no assumption of atomic sector writes.
   On an I/O error during the final sync, reopen and inspect the state
   before retrying.
4. Read under a shared lock. From byte 16, check each link and seek
   directly to its footer. Require matching offsets and checksums, a legal
   `H` and space for at least one directory node. Advance only by a
   validated `E`. A short link, missing tail, or torn final marker leaves
   the preceding root live. Readers never scan arbitrary attachment bytes
   for commit markers. A broken link with an intact backlink at EOF or
   at its indicated boundary, or a bad interior footer, signals corruption.
   Such evidence blocks rewriting the tail. A backlink alone cannot
   publish a transaction.
5. The last validated `E` selects the root at `E - 16 - 260`. There is no
   root for the empty header. On Unix the reader now releases its lock.
   Committed bytes are immutable, so writers can append while old readers
   search. On Windows readers hold the shared lock through the operation.
   Each API call gets a fresh snapshot and its own handle.

Use a local filesystem that implements file locking and durable syncs.
Do not replace or modify the file outside this protocol with users active.
Opening costs two short reads per commit, independent of payload size.
Checksums of directory nodes, records, compressed blocks and posting
lists are verified as accessed. Raw extraction verifies SHA-256. These
checks detect damage. They provide no authentication. Only open trusted collections,
especially ones that can name local files. There is no encryption.

**Removal is logical.** A zero leaf entry hides the document from all
subsequent lookups, including scoring statistics. Older transactions
and embedded bytes remain in the file. IDs are never recycled. Build a
new collection from the desired originals to reclaim space or omit old
bytes before distributing a file. Importing a collection into a new file
copies only its live documents and so has the same effect.

## Directory

A node contains 32 absolute u64 addresses followed by the CRC of the
preceding 256 bytes. Zero means absent. For `H > 0` the root level is
`floor(log2(max(1, H - 1)) / 5)`. For document `d` in `1..=H`, use slot
`((d - 1) >> (5 * level)) & 31` and descend one level. At level zero
the slot holds the address of the document record. There are at most
seven levels. Walk slots in ascending order for ID-ordered iteration.

A change appends only the nodes on the path to its key. A new root level
retains the old root in slot zero. Other subtrees are shared. The last
root alone describes all live documents.

## Record and originals

A record is `u32(json_length)`, `u32(CRC(json))` and that many JSON bytes.
The maximum record JSON size is 65,536 bytes. The object contains

| Field | Value |
|---|---|
| `info` | The document information object below |
| `base` | Absolute u64 beginning of document-local data |
| `markdown`, `index`, `lines`, `pages`, `tables`, `figures`, `chunks`, `prefixes` | Compressed byte arrays |
| `terms` | Inverted dictionary with `dir` and `buckets` |
| `words` | Sum of all emitted token frequencies in this document |

`info` has `id` (u32), `name` (display name), `media_type` (MIME string),
`size` (original byte count), `sha256` (64 lowercase hex characters),
`reference` (null or an absolute UTF-8 path), `has_original` (boolean,
version 2), `docmill_version` (package version that stored the conversion),
`pages`, `lines` and `chunks` (counts). Names can repeat. An absent
`has_original` means true. If it is true, a null reference means the
unmodified original occupies `[base - size, base)`. Otherwise the bytes are
omitted. Resolve a reference only for an explicit extraction, and verify
its size and hash.

If `has_original` is false, only the conversion is stored. Then `size` is
zero, `reference` is null, `sha256` still names the original the
conversion came from, and extraction fails instead of returning bytes.
Such a record in a version 1 file is corrupt. All storage modes keep a
complete, independent conversion.

The record JSON and the document-local data do not depend on the document
ID or on `base`. An import copies `[base - size, base)` when embedded,
then `[base, record)` byte for byte, and writes the record with the new
`id` and `base`.

## Document-local byte arrays

All remaining file pointers are **u32 relative to `base`**. Each
document's derived data and each logical array must fit in u32 bytes.
Each array descriptor `{"dir": D, "len": L}` addresses an uncompressed
logical byte string of length `L`. Split it into 16,384-byte blocks,
shortening only the last. Block `i` is an independent raw DEFLATE stream
(RFC 1951, no wrapper). The directory starts at `D` with
`ceil(L / 16384)` consecutive 12-byte entries. Entry `i` contains

- u32 compressed stream pointer
- u32 compressed byte count, at most 32,768
- u32 CRC of the compressed bytes

Streams precede their directory. Require exactly the expected decompressed
length, with a hard output bound of one block. Decode UTF-8 after joining
byte slices. A block can split a scalar.

| Array | Logical contents |
|---|---|
| `markdown` | Exact UTF-8 agent Markdown, page markers, compact tables, placeholder images and native figure labels |
| `index` | Complete compact JSON serialization of `docmill::AgentIndex` for this Markdown |
| `lines` | One pair of u32 per line, Markdown byte start and page, followed by a sentinel pair |
| `pages` | Pairs of u32 first and last lines indexed by page minus one. `(0,0)` means blank. |
| `tables`, `figures` | Pairs of u32 first and last lines indexed by the numeric suffix of `#/tables/N` or `#/pictures/N`. `(0,0)` means absent. |
| `chunks` | Fixed 64-byte rows below, indexed by chunk ID minus one |
| `prefixes` | Concatenated UTF-8 context fragments, shared across chunks where possible |

Pages, Markdown lines and chunk IDs are **one-based**. Both endpoints of
a line range are included. An unpaginated input uses page 1. The sentinel
offset equals the Markdown byte length plus one if there is no final LF,
otherwise the length itself. Its page is unused. To read lines `a..=b`,
use the byte span `[lines[a-1].start, lines[b].start - 1)`. This removes
the final separator only. A capped response never splits a UTF-8 scalar.

### Chunk row

Each row consists of 16 little-endian u32 values.

| Word indices | Meaning |
|---|---|
| 0, 1 | Page and token count for BM25 length normalization |
| 2, 3 | Inclusive first and last Markdown lines |
| 4 | Kind, 0 text, 1 table, 2 figure |
| 5 | Table or picture numeric suffix, ignored for text |
| 6, 7 | Start and exclusive end in uncompressed `markdown` |
| 8, 9 | Start and exclusive end in uncompressed `prefixes` |
| 10 through 15 | Markdown heading line for levels 1 through 6, zero where absent |

Read the prefix then the body, with no extra delimiter. Coordinates cite
the body. A prefix may contain an item caption followed by two LFs.
Subsequent pieces of a table also carry the original header and separator
followed by LF. The first piece includes them in the body. Table and figure
selectors alone return the exact agent-index range. Repeated context is
part of the chunk selector. Picture bodies preserve the original label
rows, including repetitions and associations.

The writer groups paragraphs within a page and heading. It targets
1,200 bytes for prose or up to eight data rows and about 1,200 bytes for
tables. A tall table splits between rows. A very long row or figure stays
intact. Several pieces of an oversized prose line can share line numbers.
Page marker comments are kept in the Markdown but skipped as search terms.

## Inverted dictionary and ranking

Each document has its own inverted lists. For UTF-8 term `t`, read bucket
`CRC(t) % buckets`. The writer chooses `max(1, ceil(distinct_terms / 12))`
buckets. At `terms.dir + 12 * bucket` read a u32 pointer, a u32 byte length
and a u32 CRC of the bucket. The bucket is uncompressed, bounded at 65,536
bytes and holds sorted entries up to its end. Each entry contains

1. u8 key length and that many UTF-8 key bytes, 1 to 128 bytes. Compare
   the exact key to resolve hash collisions.
2. Four u32 values giving chunk frequency, posting-list pointer,
   byte length and CRC of the encoded list.

Lists precede their bucket. Each list stores the indicated number of
postings in ascending chunk order. Integers use unsigned LEB128, seven
low bits per byte, high bit set while another byte follows. Start at ID
zero. Read `x`, add `x >> 1` to the previous ID, then use frequency one
if `x & 1` is zero or read the next integer as the frequency otherwise.
Deltas and frequencies are positive.

The [tokenizer](src/token.rs) defines the keys. It uses Unicode NFKC,
lowercase, Markdown underscore unescaping, minus normalization, µ/μ/u
and Ω/ohm folding. It distinguishes MΩ and mΩ. Identifiers include
internal underscores, hyphens, slash pins and dotted part suffixes.
Pins retain polarity and active-low markers, including `+IN`, `AIN0-`,
`/RESET` and `BUS7#`. An initial marker before a letter also gets an
unmarked index alias. A marked query still uses the complete name.
A recognized quantity emits a number, a unit and a combined key. A
number and unit separated by spaces or table dividers also emit the
combined key. Indexing adds component aliases for compound identifiers.
Search uses distinct query keys. A bare measurement needs both components
in the chunk. Other queries use the union of posting lists.

The corpus consists of all live chunks. Include context, body and active
headings in the term counts, counting a heading in its own body only once.
The current reader uses k1 = 0.6 and b = 0.2. For a chunk of length `dl`
sum the following contribution for each matched query key.

```text
idf = ln((N + 1) / (df + 0.5))
score_t = idf * tf * (1 + k1) / (tf + k1 * (1 - b + b * dl / avgdl))
```

`N` is the total number of live chunks, `df` the number containing the
term, `tf` its frequency in this chunk and `avgdl` the mean token count.
Filters retain global statistics. Ties prefer smaller document then chunk IDs.
Parameters can change independently of the file schema.

One pass obtains frequencies. A second pass merges posting cursors, keeping
one chunk block and a heap of the best `k` candidates. Only winners need
snippets. Search limits are 4,096 query bytes, 64 distinct keys, and 1,000
results, with a default of five. Heading previews read up to 512 bytes per
level. The complete headings remain in the index. Memory for search is
bounded by query, top-k and block limits. A range read needs its requested
output and block buffers. Full Markdown, index, raw bytes and listing
are explicit requests for correspondingly sized results. Conversion and
index construction require memory proportional to one input.
