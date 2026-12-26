#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT_DIR="${SCRIPT_DIR}/bin"
OUT_BIN="${OUT_DIR}/unifymem-ocr"

mkdir -p "${OUT_DIR}"

swiftc -O -parse-as-library \
  -framework AppKit \
  -framework CoreGraphics \
  -framework CoreText \
  -framework Foundation \
  -framework ImageIO \
  -framework ScreenCaptureKit \
  -framework Vision \
  "${SCRIPT_DIR}/main.swift" \
  -o "${OUT_BIN}"

chmod +x "${OUT_BIN}"
echo "Built ${OUT_BIN}"
