#!/usr/bin/env bash
# Make docmill's Docling models (the `docling` feature's docling-models folder) from the original weights on
# Hugging Face, reproducibly: pinned revisions and SHA-256 for every input, pinned packages for the export, and
# the outputs checked against scripts/docling-models.sha256.
#
#   scripts/export-docling-models.sh OUT_DIR
#
# OUT_DIR receives heron.onnx and tableformer/{encoder,decoder,bbox}.onnx and tm_config.json (about 385 MB).
# Needs curl, sha256sum, uv and about 4 GB for a throwaway Python 3.13 venv with torch (CPU), kept in OUT_DIR/.work
# and removed at the end. Licences: heron Apache-2.0, TableFormer CDLA-Permissive-2.0.
#
# Run it on an AMD x86-64 machine: the pinned bytes come from AMD CPUs (Zen 3 to Zen 5 agree). torch's MKL picks
# its sqrt and matrix code by CPU vendor, so on Intel some folded constants (batch-norm scales) come out one unit
# apart and the check below fails; no MKL setting or vendor shim evens that out.
set -euo pipefail
if [ "$(uname -m)" = x86_64 ] && ! grep -qm1 'AuthenticAMD' /proc/cpuinfo; then
  echo "export-docling-models.sh: the pinned models are made on AMD CPUs; this machine's MKL rounds differently. Run it on an AMD x86-64 machine." >&2
  exit 1
fi
out=${1:?usage: export-docling-models.sh OUT_DIR}
here=$(cd "$(dirname "$0")" && pwd)
hf=https://huggingface.co
heron_rev=8f39ad3c0b4c58e9c2d2c84a38465abf757272d8   # docling-project/docling-layout-heron
models_rev=fc0f2d45e2218ea24bce5045f58a389aed16dc23  # docling-project/docling-models v2.3.0
mkdir -p "$out"
out=$(cd "$out" && pwd)
work="$out/.work"
mkdir -p "$work/heron" "$work/tableformer"

fetch() {  # URL SHA256 DEST
  [ -f "$3" ] && echo "$2  $3" | sha256sum -c --quiet - 2>/dev/null && return
  curl -fsSL --retry 3 -o "$3.part" "$1"
  echo "$2  $3.part" | sha256sum -c --quiet -
  mv "$3.part" "$3"
}
fetch "$hf/docling-project/docling-layout-heron/resolve/$heron_rev/config.json" \
  fdea30805ce2f5666b147fca941dcdd27ad468e27d6ed21902207d3da056a97d "$work/heron/config.json"
fetch "$hf/docling-project/docling-layout-heron/resolve/$heron_rev/preprocessor_config.json" \
  cd38cd59999e7a95d68e487fbe5132df3d4e5c32a0836add57e6126ba0c4eaf1 "$work/heron/preprocessor_config.json"
fetch "$hf/docling-project/docling-layout-heron/resolve/$heron_rev/model.safetensors" \
  00333a43451945aaf89db8ca9c0a17e75d1537c17db60fdb91aa95f4c7929e0c "$work/heron/model.safetensors"
tf="$hf/docling-project/docling-models/resolve/$models_rev/model_artifacts/tableformer/accurate"
fetch "$tf/tm_config.json" 984e122ceb8ccf84d84c9d2882f6f2302a44b4f1e577babd6289892c36f3cffd "$work/tableformer/tm_config.json"
fetch "$tf/tableformer_accurate.safetensors" 2a7d6c924b3cd12fb99a09280ca9c33a89c5d60b93253617d2e088c1a40374d9 \
  "$work/tableformer/tableformer_accurate.safetensors"

uv venv -q --python 3.13 "$work/venv"
VIRTUAL_ENV="$work/venv" uv pip install -q --python "$work/venv/bin/python" \
  --index-url https://pypi.org/simple --extra-index-url https://download.pytorch.org/whl/cpu \
  --index-strategy unsafe-best-match -r "$here/export-requirements.txt"
py="$work/venv/bin/python"
# The same inputs give the same bytes: no time stamps, and hashing in Python and torch fixed.
export PYTHONHASHSEED=0 CUDA_VISIBLE_DEVICES=""
mkdir -p "$out/tableformer"
"$py" "$here/export-heron-onnx.py" "$work/heron" "$out/heron.onnx"
"$py" "$here/export-tableformer-onnx.py" "$work/tableformer" "$out/tableformer"
rm -rf "$work"
(cd "$out" && sha256sum -c "$here/docling-models.sha256")
echo "docling models in $out"
