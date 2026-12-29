#!/bin/bash
# What does a call from C into a Perry-built library cost, against the same
# library written in C? Builds both, compares their instructions, times them.
#
#   callcost.sh <perry> [all|build|compare|time|report]
#   callcost.sh <perry> inspect <perry target> <clang triple> [C flags...]
#
# Settings, all optional:
#   OUT=<dir>        where everything is built (default: ./out beside this script)
#   CC=<compiler>    the C compiler (default: cc)
#   OBJDUMP=<tool>   the disassembler (default: objdump)
#   BUILDS="name=flags;..."  the C builds to compare with
#   REPS=<n>         repetitions of each program (default 11)
#   SCALE=<x>        multiplies the number of calls (default 1)
#   CPU=<n>          Linux: the core everything is pinned to (default: the last one)
#   WAIT_WHILE=<file>  no timing while this file exists
set -eu
here=$(cd "$(dirname "$0")" && pwd)
perry=${1:?usage: callcost.sh <perry> [all|build|compare|time|report|inspect ...]}
perry=$(cd "$(dirname "$perry")" && pwd)/$(basename "$perry")
step=${2:-all}
OUT=${OUT:-$here/out}
CC=${CC:-cc}
OBJDUMP=${OBJDUMP:-objdump}
REPS=${REPS:-11}
SCALE=${SCALE:-1}
system=$(uname -s)
machine=$(uname -m)
# In TypeScript a * b + c rounds twice. C may round once unless told otherwise,
# and then it computes another number.
SAME=-ffp-contract=off
if [ -z "${BUILDS:-}" ]; then
  case $machine in
    # Perry's code is for x86-64-v3 unless --march says otherwise: v3 is the
    # like-for-like build, o2 is what a C user gets without asking.
    x86_64) BUILDS="c-v3=-O2 $SAME -march=x86-64-v3;c-o2=-O2 $SAME" ;;
    *) BUILDS="c-o2=-O2 $SAME" ;;
  esac
fi
case $system in
  Darwin) so=dylib ;;
  *) so=so ;;
esac
mkdir -p "$OUT"

# A folder with bench.ts and the memory package, where Perry writes a library.
perry_library() { # <dir> <output type> [flags...]
  local dir=$1 kind=$2; shift 2
  rm -rf "$dir"; mkdir -p "$dir/node_modules/@perryts/native/src"
  cp "$here/bench.ts" "$dir/"
  cp "$here/../../../packages/perry-native/package.json" "$dir/node_modules/@perryts/native/"
  cp "$here"/../../../packages/perry-native/src/*.ts "$dir/node_modules/@perryts/native/src/"
  (cd "$dir" && "$perry" compile bench.ts --output-type "$kind" --no-cache "$@" > perry.log 2>&1) \
    || { cat "$dir/perry.log"; exit 1; }
}

each_build() { # calls "$@" <name> <flags> for every C build
  local rest=$BUILDS entry
  while [ -n "$rest" ]; do
    entry=${rest%%;*}
    [ "$entry" = "$rest" ] && rest= || rest=${rest#*;}
    "$@" "${entry%%=*}" "${entry#*=}"
  done
}

c_library() { # <name> <flags>
  local name=$1 flags=$2
  rm -rf "$OUT/$name-shared" "$OUT/$name-static"; mkdir -p "$OUT/$name-shared" "$OUT/$name-static"
  # The header is Perry's, so both sides have the same functions and structs.
  if [ "$system" = Darwin ]; then
    $CC $flags -I"$OUT/perry-shared" -dynamiclib -install_name @rpath/libbench.dylib \
      "$here/bench.c" -o "$OUT/$name-shared/libbench.dylib"
  else
    $CC $flags -I"$OUT/perry-shared" -fPIC -shared -Wl,-soname,libbench.so \
      "$here/bench.c" -o "$OUT/$name-shared/libbench.so"
  fi
  $CC $flags -I"$OUT/perry-shared" -c "$here/bench.c" -o "$OUT/$name-static/bench.o"
  (cd "$OUT/$name-static" && ar rcs libbench.a bench.o)
}

program() { # <name>: the one driver object against a library of each kind
  $CC "$OUT/driver.o" -L"$OUT/$1-shared" -lbench -Wl,-rpath,"$OUT/$1-shared" -o "$OUT/run-shared-$1"
  $CC "$OUT/driver.o" "$OUT/$1-static/libbench.a" -lm -o "$OUT/run-static-$1"
}

build() {
  perry_library "$OUT/perry-shared" cdylib
  perry_library "$OUT/perry-static" cstaticlib
  cmp "$OUT/perry-shared/bench.h" "$OUT/perry-static/bench.h"
  each_build c_library
  # No link-time optimisation and another translation unit: no call can be inlined.
  $CC -O2 -std=c11 -Wall -Wextra -I"$OUT/perry-shared" -c "$here/driver.c" -o "$OUT/driver.o"
  program perry
  each_build c_program
  {
    echo "system: $system $machine"
    echo "perry: $("$perry" --version 2>&1 | head -1)"
    echo "cc: $($CC --version | head -1)"
    echo "C builds: $BUILDS"
    ls -l "$OUT"/*-shared/libbench.$so "$OUT"/*-static/libbench.a | awk '{print $5, $NF}'
  } > "$OUT/build.txt"
  cat "$OUT/build.txt"
}
c_program() { program "$1"; }

compare_one() { # <name> <flags>
  for kind in shared static; do
    lib=libbench.$so; [ $kind = static ] && lib=libbench.a
    python3 "$here/callcost.py" compare "$OBJDUMP" "$OUT/perry-shared/bench.h" \
      "perry-$kind" "$OUT/perry-$kind/$lib" "$1-$kind" "$OUT/$1-$kind/$lib" \
      > "$OUT/compare-$kind-$1.txt"
    grep -E "^## |functions identical" "$OUT/compare-$kind-$1.txt"
  done
}

compare() {
  each_build compare_one
  # The calls of the driver, once: each must be a real call of the library.
  $OBJDUMP -d -r --no-show-raw-insn "$OUT/driver.o" | grep -E "\b(call|bl|jmp|b)\b.*|R_.*PLT|BRANCH" \
    | grep -E "addU32|itemValue|sum|seriesAt" | head -12 > "$OUT/driver-calls.txt" || true
  echo "calls in the driver: see $OUT/driver-calls.txt"
}

run_one() { # <repetition> <kind> <name>
  local pin=""
  if [ "$system" = Linux ] && command -v taskset > /dev/null; then
    pin="taskset -c ${CPU:-$(($(nproc) - 1))}"
  fi
  $pin "$OUT/run-$2-$3" "$SCALE" | sed "s/^/$1 $2 $3 /" >> "$OUT/times.txt"
}

names() { each_build echo | cut -d" " -f1; }

timing() {
  : > "$OUT/times.txt"
  local all="perry $(names | tr '\n' ' ')" turned
  turned=$(echo $all | tr ' ' '\n' | sed '1!G;h;$!d' | tr '\n' ' ')
  echo "before: $(uptime)" > "$OUT/load.txt"
  for rep in $(seq 1 "$REPS"); do
    while [ -n "${WAIT_WHILE:-}" ] && [ -e "$WAIT_WHILE" ]; do sleep 20; done
    # Perry first in odd repetitions, last in even ones.
    order=$all; [ $((rep % 2)) = 0 ] && order=$turned
    for kind in shared static; do
      for name in $order; do run_one "$rep" "$kind" "$name"; done
    done
    echo "after repetition $rep: $(uptime)" >> "$OUT/load.txt"
  done
  cat "$OUT/load.txt"
}

report() {
  python3 "$here/callcost.py" report "$OUT/times.txt" "$OUT"/compare-*.txt | tee "$OUT/report.md"
}

# Perry's object for another system against clang's for the same one. Nothing is
# linked or run.
inspect() { # <perry target> <clang triple> [C flags...]
  local target=$1 triple=$2; shift 2
  local dir="$OUT/inspect-$target"
  perry_library "$dir/perry" cstaticlib --target "$target"
  mkdir -p "$dir/c"
  $CC --target="$triple" -O2 $SAME "$@" -isystem "$here/cross" -I"$dir/perry" -c "$here/bench.c" -o "$dir/c/bench.o"
  python3 "$here/callcost.py" compare "$OBJDUMP" "$dir/perry/bench.h" \
    "perry-$target" "$dir/perry/libbench.a" "clang-$triple" "$dir/c/bench.o" > "$dir/compare.txt"
  grep -E "^## |functions identical|DIFFER" "$dir/compare.txt"
}

case $step in
  build) build ;;
  compare) compare ;;
  time) timing ;;
  report) report ;;
  inspect) shift 2; inspect "$@" ;;
  all) build; compare; timing; report ;;
  *) echo "unknown step $step" >&2; exit 2 ;;
esac
