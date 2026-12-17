#!/usr/bin/env bash
# Build docling-parse 7.29.0 (the version Docling 2.157 uses) as static libraries for
# docmill's `docling` feature. Usage: scripts/build-docling-parse.sh OUT_DIR
# Then build docmill with DOCLING_PARSE_BUILD=OUT_DIR, and ship OUT_DIR/src/docling_parse/pdf_resources
# as docling-parse-resources beside the docmill executable (or set DOCMILL_DOCLING_RESOURCES).
# Needs cmake, ninja, a C++20 compiler, git and zlib headers; CMake fetches qpdf, Blend2D, FreeType,
# libjpeg, OpenJPEG, lcms2 and the JBIG2 decoder at the tags docling-parse pins. On Windows, run it from
# Git Bash in an MSVC developer environment, with ZLIB_ROOT set to a static zlib built with /MD and PYTHON=python.
set -euo pipefail
out=${1:?usage: build-docling-parse.sh OUT_DIR}
version=7.29.0
sha256=c69d63f1383a69bd476202698eb56844284196be18c7f32effc3d72ed1faac6a
url=https://files.pythonhosted.org/packages/ff/e9/f3b40edceab586c7ff39448f26e1f7e689bc87614894ae63d9845558ec28/docling_parse-$version.tar.gz
mkdir -p "$out"
cd "$out"
[ -f docling_parse.tar.gz ] || curl -fsSL -o docling_parse.tar.gz "$url"
echo "$sha256  docling_parse.tar.gz" | sha256sum -c -
if [ ! -d src ]; then
  tar -xzf docling_parse.tar.gz
  mv "docling_parse-$version" src
  # The Python binding is not needed: cut the CMake file before it.
  "${PYTHON:-python3}" - src/CMakeLists.txt <<'EOF'
import sys
p = sys.argv[1]
t = open(p, encoding="utf-8", newline="").read()
open(p, "w", encoding="utf-8", newline="").write(t[: t.index("find_package(pybind11 CONFIG REQUIRED)")])
EOF
fi
cmake -S src -B build -G Ninja -DCMAKE_BUILD_TYPE=Release
# The external projects must exist before Ninja resolves the static libraries.
cmake --build build --target $(ninja -C build -t targets all | grep -o '^extlib_[a-z0-9_]*' | sort -u)
cmake --build build --target parse
echo "docling-parse built in $out"
