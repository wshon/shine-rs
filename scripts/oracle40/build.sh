#!/bin/sh
# Build the Shine 4.0 C oracle encoder from ref/shine40 (pinned submodule).
set -eu
cd "$(dirname "$0")/../.."
CC=${CC:-cc}
LIB=ref/shine40/src/lib
OUT=${1:-/tmp/shine-oracle40}
$CC -O2 -w -I"$LIB" -o "$OUT" \
  scripts/oracle40/encode.c \
  "$LIB"/bitstream.c "$LIB"/huffman.c \
  "$LIB"/kernels.c "$LIB"/kernels_arm.c "$LIB"/kernels_x86.c \
  "$LIB"/l3bitstream.c "$LIB"/l3loop.c "$LIB"/l3mdct.c \
  "$LIB"/info.c "$LIB"/l3subband.c "$LIB"/layer3.c \
  "$LIB"/resample.c "$LIB"/reservoir.c "$LIB"/tables.c \
  "$LIB"/precomputed_tables.c "$LIB"/psy.c \
  -lm
echo "built $OUT"
