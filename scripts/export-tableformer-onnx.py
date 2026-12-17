#!/usr/bin/env python3
"""Export Docling's TableFormer (accurate) to three ONNX graphs for docmill.

Run in a throwaway venv with torch (cpu), onnx, onnxruntime and
docling-ibm-models 4.0.5:

    python scripts/export-tableformer-onnx.py WEIGHTS_DIR OUT_DIR

WEIGHTS_DIR is model_artifacts/tableformer/accurate of docling-project/docling-models
v2.3.0 (tableformer_accurate.safetensors and tm_config.json). OUT_DIR receives
encoder.onnx, decoder.onnx, bbox.onnx and a copy of tm_config.json.

TableModel04_rs.predict runs a Python loop; docmill (src/docling/table.rs) drives
the same loop and runs the networks as these graphs:

* encoder.onnx: image (1,3,448,448) -> memory (784,1,512), the tag transformer
  encoder output, and bbox_feat (1,784,512), the bbox decoder's filtered features.
* decoder.onnx: one greedy step. tags (L,1) int64 (all tags so far, from <start>),
  memory, cache (L-1,6,512) (each decoder layer's output for earlier positions)
  -> logits (1,13) and step (1,6,512), each layer's output for the new position.
  The caller appends step to cache; step[0,5] is the tag's hidden state.
* bbox.onnx: bbox_feat and tag_h (N,512) -> classes (N,3) logits and boxes (N,4)
  (cx, cy, w, h after the sigmoid), BBoxDecoder.inference for N cells at once.
"""

import json
import shutil
import sys
from pathlib import Path

import torch
import torch.nn as nn
from safetensors.torch import load_model

from docling_ibm_models.tableformer.models.table04_rs.tablemodel04_rs import TableModel04_rs


class Encoder(nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, image):
        tt = self.m._tag_transformer
        enc_out = self.m._encoder(image)  # (1,28,28,256)
        x = tt._input_filter(enc_out.permute(0, 3, 1, 2)).permute(0, 2, 3, 1)
        x = x.reshape(1, -1, x.size(-1)).permute(1, 0, 2)  # (784,1,512)
        # predict() passes an all-False mask, which masks nothing: adding its
        # zeros to the attention scores changes no value, so the graph leaves it out.
        memory = tt._encoder(x)
        bd = self.m._bbox_decoder
        f = bd._input_filter(enc_out.permute(0, 3, 1, 2)).permute(0, 2, 3, 1)
        bbox_feat = f.reshape(1, -1, f.size(3))
        return memory, bbox_feat


class DecoderStep(nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, tags, memory, cache):
        tt = self.m._tag_transformer
        emb = tt._positional_encoding(tt._embedding(tags))  # (L,1,512)
        output = emb
        step = []
        for i, mod in enumerate(tt._decoder.layers):
            output = mod(output, memory)  # (1,1,512)
            step.append(output)
            output = torch.cat([cache[:, i].unsqueeze(1), output], dim=0)
        logits = tt._fc(output[-1, :, :])
        return logits, torch.cat(step, dim=1)  # (1,6,512)


class BBoxHead(nn.Module):
    def __init__(self, m):
        super().__init__()
        self.bd = m._bbox_decoder

    def forward(self, bbox_feat, tag_h):
        bd = self.bd
        n = tag_h.shape[0]
        h = bd._init_h(bbox_feat.mean(dim=1)).expand(n, -1)  # (N,512)
        att = bd._attention
        att1 = att._encoder_att(bbox_feat)  # (1,784,A)
        att2 = att._tag_decoder_att(tag_h)  # (N,A)
        att3 = att._language_att(h)  # (N,A)
        a = att._full_att(att._relu(att1 + att2.unsqueeze(1) + att3.unsqueeze(1))).squeeze(2)
        alpha = att._softmax(a)  # (N,784)
        awe = (bbox_feat * alpha.unsqueeze(2)).sum(dim=1)  # (N,512)
        gate = bd._sigmoid(bd._f_beta(h))
        awe = gate * awe
        h = awe * h
        return bd._class_embed(h), bd._bbox_embed(h).sigmoid()


def main():
    weights, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    config = json.loads((weights / "tm_config.json").read_text())
    config["model"]["save_dir"] = str(weights)
    init_data = {"word_map": config["dataset_wordmap"]}
    model = TableModel04_rs(config, init_data, "cpu")
    missing, unexpected = load_model(model, str(weights / "tableformer_accurate.safetensors"), device="cpu")
    assert not missing and not unexpected, (missing, unexpected)
    model.eval()
    torch.manual_seed(0)
    image = torch.rand(1, 3, 448, 448)
    with torch.no_grad():
        enc = Encoder(model).eval()
        memory, bbox_feat = enc(image)
        # No constant folding: torch would fold batch-norm constants with MKL, whose sqrt and SGEMM round by CPU
        # vendor (Intel and AMD bytes differed). ONNX Runtime folds them when it loads the model instead.
        torch.onnx.export(
            enc, (image,), out / "encoder.onnx", input_names=["image"],
            output_names=["memory", "bbox_feat"], opset_version=17, dynamo=False, do_constant_folding=False,
        )
        dec = DecoderStep(model).eval()
        tags = torch.tensor([[2], [5], [5]], dtype=torch.long)
        cache = torch.rand(2, 6, 512)
        torch.onnx.export(
            dec, (tags, memory, cache), out / "decoder.onnx",
            input_names=["tags", "memory", "cache"], output_names=["logits", "step"],
            dynamic_shapes={"tags": {0: torch.export.Dim("len", min=1, max=1025)},
                            "memory": None, "cache": {0: torch.export.Dim("past", min=0, max=1024)}},
            opset_version=18, dynamo=True, external_data=False,
        )
        head = BBoxHead(model).eval()
        tag_h = torch.rand(4, 512)
        torch.onnx.export(
            head, (bbox_feat, tag_h), out / "bbox.onnx",
            input_names=["bbox_feat", "tag_h"], output_names=["classes", "boxes"],
            dynamic_shapes={"bbox_feat": None, "tag_h": {0: torch.export.Dim("cells", min=1, max=1024)}},
            opset_version=18, dynamo=True, external_data=False,
        )
    for name in ("decoder.onnx", "bbox.onnx"):
        strip_debug(out / name)
    shutil.copyfile(weights / "tm_config.json", out / "tm_config.json")


def strip_debug(path):
    """The dynamo exporter records each node's Python stack trace, with the script's path, so the same export from
    another folder would give other bytes. Drop that per-node debug metadata; the graph itself is unchanged."""
    import onnx

    model = onnx.load(str(path))

    def clean(graph):
        for node in graph.node:
            del node.metadata_props[:]
            for attr in node.attribute:
                if attr.HasField("g"):
                    clean(attr.g)
                for g in attr.graphs:
                    clean(g)

    clean(model.graph)
    for f in model.functions:
        for node in f.node:
            del node.metadata_props[:]
    onnx.save(model, str(path))


if __name__ == "__main__":
    main()
