"""Export docling-layout-heron (8f39ad3c) to ONNX: pixel_values[B,3,640,640] -> logits, pred_boxes."""
import sys
import numpy as np
import torch
from transformers import AutoModelForObjectDetection

SNAP = "/home/speck/.cache/huggingface/hub/models--docling-project--docling-layout-heron/snapshots/8f39ad3c0b4c58e9c2d2c84a38465abf757272d8"
out = sys.argv[1]
model = AutoModelForObjectDetection.from_pretrained(SNAP).eval()


class Wrap(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, pixel_values):
        o = self.m(pixel_values=pixel_values)
        return o.logits, o.pred_boxes


w = Wrap(model).eval()
x = torch.rand(1, 3, 640, 640)
with torch.inference_mode():
    ref = w(x)
torch.onnx.export(w, (x,), out, input_names=["pixel_values"], output_names=["logits", "pred_boxes"],
                  dynamic_axes={"pixel_values": {0: "batch"}, "logits": {0: "batch"}, "pred_boxes": {0: "batch"}},
                  opset_version=17, dynamo=False)
import onnxruntime as ort
s = ort.InferenceSession(out, providers=["CPUExecutionProvider"])
got = s.run(None, {"pixel_values": x.numpy()})
for r, g, n in zip(ref, got, ["logits", "pred_boxes"]):
    print(n, float(np.abs(r.numpy() - g).max()))
