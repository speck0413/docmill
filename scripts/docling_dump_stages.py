"""Run Docling exactly as docrag does and record every stage's per-page output.

usage: dump_stages.py PDF OUTDIR [first_page last_page]
Writes OUTDIR/doc.json (final DoclingDocument), OUTDIR/pages/NNNN.json with:
  size, cells (textline cells, top-left), img1_sha/img2_sha (page images at scale 1 and 2),
  raw (layout clusters before post-processing), post (after), tables (table predictions), assembled.
"""
import hashlib, json, sys, threading
from pathlib import Path

sys.path.insert(0, "/home/speck/Documents/projects/docling-rag/src")
from docrag_ingest.ingest import _converter
from docling.datamodel.base_models import InputFormat

src, out = Path(sys.argv[1]), Path(sys.argv[2])
page_range = (int(sys.argv[3]), int(sys.argv[4])) if len(sys.argv) > 4 else None
(out / "pages").mkdir(parents=True, exist_ok=True)
conv = _converter(False)
pipe = conv._get_pipeline(InputFormat.PDF)
lock = threading.Lock()
rec = {}


def slot(page):
    with lock:
        return rec.setdefault(page.page_no, {})


def cl(c):
    return {"id": c.id, "label": c.label.value, "conf": c.confidence,
            "bbox": [c.bbox.l, c.bbox.t, c.bbox.r, c.bbox.b],
            "cells": [x.index for x in c.cells],
            "children": [cl(k) for k in c.children]}


def wrap(model, key, fn):
    orig = model.__call__

    def call(conv_res, page_batch, *a, **k):
        for p in orig(conv_res, page_batch, *a, **k):
            try:
                slot(p)[key] = fn(p)
            except Exception as e:  # record, keep converting
                slot(p)[key] = {"error": repr(e)}
            yield p
    model.__call__ = call
    type(model).__call__ = lambda self, *a, **k: self.__dict__["__call__"](*a, **k)


def pre(p):
    seg = p._backend.get_segmented_page() if p._backend else None
    cells = []
    for c in p.cells:
        r = c.rect
        cells.append({"index": c.index, "text": c.text, "orig": c.orig,
                      "rect": [r.r_x0, r.r_y0, r.r_x1, r.r_y1, r.r_x2, r.r_y2, r.r_x3, r.r_y3],
                      "from_ocr": c.from_ocr, "conf": c.confidence,
                      "origin": r.coord_origin.value})
    d = {"size": [p.size.width, p.size.height], "cells": cells}
    for s in (1.0, 2.0):
        im = p.get_image(scale=s)
        d[f"img{int(s)}"] = [im.width, im.height, hashlib.sha256(im.tobytes()).hexdigest()]
    return d


def tables(p):
    ts = p.predictions.tablestructure
    if ts is None:
        return None
    return {str(k): json.loads(v.model_dump_json()) for k, v in ts.table_map.items()}


def assembled(p):
    if p.assembled is None:
        return None
    return [{"label": e.label.value, "id": e.id, "text": e.text, "type": type(e).__name__}
            for e in p.assembled.elements]


wrap(pipe.preprocessing_model, "pre", pre)
wrap(pipe.layout_model, "raw", lambda p: [cl(c) for c in p.predictions.layout.clusters])
wrap(pipe.layout_postprocessing_model, "post", lambda p: [cl(c) for c in p.predictions.layout.clusters])
wrap(pipe.table_model, "tables", tables)
wrap(pipe.assemble_model, "assembled", assembled)

kw = {"page_range": page_range} if page_range else {}
res = conv.convert(str(src), **kw)
(out / "confidence.json").write_text(res.confidence.model_dump_json())
(out / "doc.json").write_text(json.dumps(res.document.export_to_dict()))
for no, d in rec.items():
    (out / "pages" / f"{no:04d}.json").write_text(json.dumps(d))
print("pages", len(rec), res.status)
