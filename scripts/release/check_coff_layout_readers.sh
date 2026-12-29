#!/usr/bin/env bash
# One object of a COFF stdlib archive refers to each runtime layout symbol.
#
# `perry_runtime_layout_<NAME>` is a weak external, and MSVC link.exe rejects
# two objects that give one weak external different defaults (LNK1227). The
# runtime's `perry_layout_reader_<NAME>` is the only reader (see
# crates/perry-runtime/src/object/runtime_layouts.rs); an optimizer that folds
# the reader puts the reference in every object that births the layout.
#
#   scripts/release/check_coff_layout_readers.sh target/x86_64-pc-windows-msvc/prod/perry_stdlib.lib
set -euo pipefail
lib="${1:?usage: check_coff_layout_readers.sh <perry_stdlib.lib>}"
if ! listing=$(llvm-nm --format=just-symbols "$lib"); then
  echo "::error::llvm-nm could not read all of $lib"
  exit 1
fi
symbols=$(tr -d '\r' <<<"$listing" | grep '^perry_runtime_layout_' || true)
if [ -z "$symbols" ]; then
  echo "::error::$lib refers to no perry_runtime_layout_ symbol: nothing was checked"
  exit 1
fi
shared=$(sort <<<"$symbols" | uniq -d)
if [ -n "$shared" ]; then
  echo "::error::several objects of $lib refer to these layout symbols (LNK1227 at link):" $shared
  exit 1
fi
echo "ok: $lib has one reader for each of $(wc -l <<<"$symbols" | tr -d ' ') runtime layouts"
