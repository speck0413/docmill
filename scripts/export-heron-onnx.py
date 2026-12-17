"""Export docling-layout-heron (8f39ad3c) to ONNX: pixel_values[B,3,640,640] -> logits, pred_boxes.

    python scripts/export-heron-onnx.py WEIGHTS_DIR OUT_FILE

WEIGHTS_DIR holds the Hugging Face snapshot's config.json, preprocessor_config.json and model.safetensors.
scripts/export-docling-models.sh runs this with pinned weights and packages.
"""
import sys
import numpy as np
import torch
from transformers import AutoModelForObjectDetection

weights, out = sys.argv[1], sys.argv[2]
model = AutoModelForObjectDetection.from_pretrained(weights).eval()


class Wrap(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, pixel_values):
        o = self.m(pixel_values=pixel_values)
        return o.logits, o.pred_boxes


w = Wrap(model).eval()
torch.manual_seed(0)
x = torch.rand(1, 3, 640, 640)
with torch.inference_mode():
    ref = w(x)
# No constant folding: torch would fold batch-norm constants with MKL, whose sqrt and SGEMM round by CPU vendor
# (Intel and AMD bytes differed). ONNX Runtime folds them when it loads the model instead.
torch.onnx.export(w, (x,), out, input_names=["pixel_values"], output_names=["logits", "pred_boxes"],
                  dynamic_axes={"pixel_values": {0: "batch"}, "logits": {0: "batch"}, "pred_boxes": {0: "batch"}},
                  opset_version=17, dynamo=False, do_constant_folding=False)
import onnxruntime as ort
s = ort.InferenceSession(out, providers=["CPUExecutionProvider"])
got = s.run(None, {"pixel_values": x.numpy()})
for r, g, n in zip(ref, got, ["logits", "pred_boxes"]):
    print(n, float(np.abs(r.numpy() - g).max()))
