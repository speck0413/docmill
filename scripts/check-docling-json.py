#!/usr/bin/env python3
"""Dev-only smoke test for DoclingDocument JSON. No Docling pipeline needed.

Pass the output directory of one or more `docmill convert --to json` runs,
or list individual JSON files. Each is loaded, checked and exported in memory.
The script does not install dependencies, modify the inputs or fetch images.
"""

import argparse
import gc
from importlib.metadata import version
from pathlib import Path
import sys

from docling_core.types.doc import DoclingDocument, DocItemLabel, TextItem


def check(path: Path) -> tuple[int, int]:
    doc = DoclingDocument.load_from_json(path)
    markdown = doc.export_to_markdown()
    if not isinstance(markdown, str):
        raise TypeError("export_to_markdown did not return a string")

    # The Python Markdown exporter normally skips picture children. Resolve
    # them separately, exactly as a consumer indexing the native text can.
    count = 0
    for picture in doc.pictures:
        rows = getattr(picture.meta, "docmill__label_rows", None)
        if rows is None:
            continue
        pages = {p.page_no for p in picture.prov}
        labels = []
        for ref in picture.children:
            item = ref.resolve(doc)
            if item.label != DocItemLabel.TEXT:
                continue
            if not isinstance(item, TextItem) or not item.text.strip():
                raise ValueError(f"empty or invalid label under {picture.self_ref}")
            if item.parent is None or item.parent.cref != picture.self_ref:
                raise ValueError(f"{item.self_ref} has an inconsistent parent")
            if len(item.prov) != 1:
                raise ValueError(f"{item.self_ref} needs one provenance entry")
            p = item.prov[0]
            if p.page_no not in pages or p.page_no not in doc.pages:
                raise ValueError(f"{item.self_ref} is on the wrong page")
            if p.charspan != (0, len(item.text)):
                raise ValueError(f"{item.self_ref} has an invalid character range")
            if not (p.bbox.l < p.bbox.r and p.bbox.b < p.bbox.t):
                raise ValueError(f"{item.self_ref} has an invalid PDF bounding box")
            labels.append(item.text)
        if not all(isinstance(n, int) and n > 0 for n in rows) or sum(rows) != len(labels):
            raise ValueError(f"{picture.self_ref} has inconsistent label rows")
        count += len(labels)
    return len(markdown.encode()), count


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", type=Path, nargs="+")
    parser.add_argument("--expect-count", type=int, help="fail if any outputs are missing")
    args = parser.parse_args()
    files = sorted(
        {
            f
            for path in args.paths
            for f in (path.rglob("*.json") if path.is_dir() else [path])
            if not f.name.endswith(".index.json")
        }
    )
    if not files:
        parser.error("no Docling JSON files found")
    print(f"docling-core {version('docling-core')}", file=sys.stderr)
    print("result\tmarkdown_bytes\tlabel_items\tfile", flush=True)
    failures = 0
    for path in files:
        try:
            size, labels = check(path)
            print(f"PASS\t{size}\t{labels}\t{path}", flush=True)
        except Exception as exc:  # continue through all inputs
            failures += 1
            print(f"FAIL\t-\t-\t{path}", flush=True)
            print(f"{path}: {type(exc).__name__}: {str(exc)[:1500]}", file=sys.stderr)
        gc.collect()
    print(f"{len(files) - failures}/{len(files)} passed", file=sys.stderr)
    if args.expect_count is not None and len(files) != args.expect_count:
        print(f"Expected {args.expect_count} files, found {len(files)}", file=sys.stderr)
        return 1
    return int(failures > 0)


if __name__ == "__main__":
    sys.exit(main())
