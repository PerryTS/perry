#!/usr/bin/env bash
# Page-heap gate: compiled programs run under the heap's own checkers, and the
# checkers are shown to fail when the collector is broken on purpose.
#
#   scripts/gc/pheap_gate.sh <perry> [WORKDIR]
#   scripts/gc/pheap_gate.sh --self-test
#
# Programs: benchmarks/gates/gc_ratchet/probes/*.ts and tests/fixtures/gc_stress/*.ts.
# Node runs each program first; its output is the expected output of every row.
#
# Rows per program
#   verify  PHEAP_VERIFY=1: exit 0, the expected output, `[pheap-exit] verify=ok`.
#   poison  PHEAP_POISON=1: exit 0, the expected output, a `[poison]` report.
#   off     (stress programs) no switch: the expected output, no checker line.
# The stress programs must also collect (young and full collections counted
# from the exit report), so a heap that never collects cannot pass.
#
# Sabotage rows (stress program `gcstress` only)
#   PHEAP_SABOTAGE=nostack     the scan reads no stack word
#   PHEAP_SABOTAGE=remembered  old-to-young stores are not remembered
# Each must FAIL (non-zero exit or different output) within SABOTAGE_RUNS runs.
# A sabotage run that passes fails the gate: the checkers would then be unable
# to see a real defect of the same kind.
#
# The gate needs node on PATH. It uses the runtime next to <perry> unless
# PERRY_RUNTIME_DIR is set.
set -u

SABOTAGE_RUNS=${SABOTAGE_RUNS:-6}
RUN_TIMEOUT=${RUN_TIMEOUT:-900}
MIN_YOUNG=${MIN_YOUNG:-10}
MIN_FULL=${MIN_FULL:-1}

rows=0
failed=0
summary=""

note() { rows=$((rows + 1)); summary="$summary$1"$'\n'; echo "$1"; }
fail() { failed=$((failed + 1)); note "FAIL $1"; }
pass() { note "ok   $1"; }

# run_limited <seconds> <command...>: the command's exit status, 124 on timeout.
run_limited() {
  local secs=$1
  shift
  if command -v timeout >/dev/null 2>&1; then
    timeout "$secs" "$@"
    return $?
  fi
  "$@" &
  local pid=$!
  ( sleep "$secs"; kill -9 "$pid" 2>/dev/null ) >/dev/null 2>&1 &
  local watchdog=$!
  wait "$pid"
  local rc=$?
  kill "$watchdog" 2>/dev/null
  wait "$watchdog" 2>/dev/null
  return $rc
}

same_output() { cmp -s <(tr -d '\r' < "$1") <(tr -d '\r' < "$2"); }

count_of() { # count_of <stderr file> <youngs|fulls>: from the exit report, 0 if absent
  local n
  n=$(grep -a '^\[pheap-exit\]' "$1" | grep -ao " $2=[0-9]*" | head -1 | cut -d= -f2)
  echo "${n:-0}"
}

# run_checked <row> <kind> <expected> <out> <err> <must_collect> -- <env and command...>
#   kind = verify | poison
run_checked() {
  local row=$1 kind=$2 expected=$3 out=$4 err=$5 must_collect=$6
  shift 7
  run_limited "$RUN_TIMEOUT" env PHEAP_EXIT_REPORT=1 "$@" > "$out" 2> "$err"
  local rc=$?
  local youngs fulls
  youngs=$(count_of "$err" youngs)
  fulls=$(count_of "$err" fulls)
  local what="$row rc=$rc youngs=$youngs fulls=$fulls"
  if [ "$rc" -ne 0 ]; then
    fail "$what: exit status ($(grep -a 'FATAL' "$err" | head -1 | cut -c1-160))"
  elif ! same_output "$expected" "$out"; then
    fail "$what: output differs from node"
  elif ! grep -aq '^\[pheap-exit\] verify=ok' "$err"; then
    fail "$what: no '[pheap-exit] verify=ok' line, so the heap check did not run"
  elif [ "$kind" = poison ] && ! grep -aq '^\[poison\] freed_cells=' "$err"; then
    fail "$what: no '[poison]' report, so freed cells were not poisoned"
  elif [ "$must_collect" = 1 ] && { [ "$youngs" -lt "$MIN_YOUNG" ] || [ "$fulls" -lt "$MIN_FULL" ]; }; then
    fail "$what: fewer than $MIN_YOUNG young or $MIN_FULL full collections"
  else
    pass "$what"
  fi
}

# run_off <row> <expected> <out> <err> -- <env and command...>: the checkers are
# silent when nobody asked for them.
run_off() {
  local row=$1 expected=$2 out=$3 err=$4
  shift 5
  run_limited "$RUN_TIMEOUT" env -u PHEAP_VERIFY -u PHEAP_POISON -u PHEAP_EXIT_REPORT "$@" > "$out" 2> "$err"
  local rc=$?
  if [ "$rc" -ne 0 ]; then
    fail "$row rc=$rc: exit status"
  elif ! same_output "$expected" "$out"; then
    fail "$row rc=$rc: output differs from node"
  elif grep -aqE '^\[(pheap-exit|poison)' "$err"; then
    fail "$row rc=$rc: a checker reported although it is off"
  else
    pass "$row rc=$rc"
  fi
}

# run_sabotage <row> <expected> <out> <err> -- <env and command...>: must fail.
run_sabotage() {
  local row=$1 expected=$2 out=$3 err=$4
  shift 5
  local i rc
  for i in $(seq 1 "$SABOTAGE_RUNS"); do
    run_limited "$RUN_TIMEOUT" env PHEAP_EXIT_REPORT=1 "$@" > "$out" 2> "$err"
    rc=$?
    if [ "$rc" -eq 124 ]; then
      fail "$row: run $i timed out, which shows nothing"
      return
    fi
    if [ "$rc" -ne 0 ] || ! same_output "$expected" "$out"; then
      pass "$row: caught at run $i (rc=$rc)"
      return
    fi
  done
  fail "$row: $SABOTAGE_RUNS runs passed with the collector broken"
}

finish() {
  echo
  echo "page-heap gate: $rows rows, $failed failed"
  [ "$failed" -eq 0 ]
}

self_test() {
  local t
  t=$(mktemp -d)
  trap 'rm -rf "$t"' RETURN
  printf 'a\nb\n' > "$t/expected"
  # A stand-in program: prints MODE-dependent output and exit report.
  cat > "$t/prog" <<'PROG'
#!/usr/bin/env bash
case "${MODE:-good}" in
  good) printf 'a\nb\n'; echo "[poison] freed_cells=4 youngs=20 fulls=2" >&2
        echo "[pheap-exit] verify=ok cells=1 fulls=2 map_calls=1 youngs=20 remset_max=0" >&2 ;;
  wrong) printf 'a\nc\n'; echo "[pheap-exit] verify=ok cells=1 fulls=2 map_calls=1 youngs=20" >&2 ;;
  crash) printf 'a\n'; exit 139 ;;
  noreport) printf 'a\nb\n' ;;
  nopoison) printf 'a\nb\n'; echo "[pheap-exit] verify=ok cells=1 fulls=2 map_calls=1 youngs=20" >&2 ;;
  idle) printf 'a\nb\n'; echo "[poison] freed_cells=0 youngs=0 fulls=0" >&2
        echo "[pheap-exit] verify=ok cells=1 fulls=0 map_calls=1 youngs=0" >&2 ;;
esac
PROG
  local bad=0 mode kind want
  check() { # check <want: 0 = row passes, 1 = row fails> <kind> <must_collect> <mode>
    want=$1; kind=$2; mode=$4
    local before=$failed
    run_checked "self-test $kind $mode" "$kind" "$t/expected" "$t/out" "$t/err" "$3" -- MODE="$mode" bash "$t/prog" >/dev/null
    local got=$((failed - before))
    [ "$got" -eq "$want" ] || { echo "self-test: $kind/$mode gave $got failures, wanted $want"; bad=1; }
  }
  check 0 verify 1 good
  check 0 poison 1 good
  check 1 verify 0 wrong
  check 1 verify 0 crash
  check 1 verify 0 noreport
  check 1 poison 0 nopoison
  check 0 verify 0 idle
  check 1 verify 1 idle
  local before=$failed
  SABOTAGE_RUNS=2 run_sabotage "self-test sabotage crash" "$t/expected" "$t/out" "$t/err" -- MODE=crash bash "$t/prog" >/dev/null
  [ "$failed" -eq "$before" ] || { echo "self-test: a crashing sabotage run was not counted as caught"; bad=1; }
  SABOTAGE_RUNS=2 run_sabotage "self-test sabotage wrong" "$t/expected" "$t/out" "$t/err" -- MODE=wrong bash "$t/prog" >/dev/null
  [ "$failed" -eq "$before" ] || { echo "self-test: a wrong-output sabotage run was not counted as caught"; bad=1; }
  before=$failed
  run_off "self-test off silent" "$t/expected" "$t/out" "$t/err" -- MODE=noreport bash "$t/prog" >/dev/null
  [ "$failed" -eq "$before" ] || { echo "self-test: a silent run was not accepted as off"; bad=1; }
  run_off "self-test off talks" "$t/expected" "$t/out" "$t/err" -- MODE=good bash "$t/prog" >/dev/null
  [ "$failed" -eq $((before + 1)) ] || { echo "self-test: a checker that reports while off did not fail"; bad=1; }
  before=$failed
  SABOTAGE_RUNS=2 run_sabotage "self-test sabotage survives" "$t/expected" "$t/out" "$t/err" -- MODE=good bash "$t/prog" >/dev/null
  [ "$failed" -eq $((before + 1)) ] || { echo "self-test: a sabotage run that passes did not fail the gate"; bad=1; }
  if [ "$bad" -ne 0 ]; then
    echo "pheap_gate self-test FAILED"
    return 1
  fi
  echo "pheap_gate self-test passed"
}

if [ "${1:-}" = "--self-test" ]; then
  self_test
  exit $?
fi

if [ $# -lt 1 ]; then
  sed -n '2,8p' "$0"
  exit 2
fi

perry=$1
work=${2:-$(mktemp -d)}
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$work"
exe=""
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) exe=".exe" ;; esac
[ -x "$perry" ] || { echo "error: $perry is not an executable"; exit 2; }
command -v node >/dev/null 2>&1 || { echo "error: node is not on PATH"; exit 2; }
if [ -z "${PERRY_RUNTIME_DIR:-}" ]; then
  PERRY_RUNTIME_DIR=$(cd "$(dirname "$perry")" && pwd)
  export PERRY_RUNTIME_DIR
fi
export PERRY_NO_AUTO_OPTIMIZE=1

# Sizes: the verify rows check the whole heap at every refill, so they run the
# stress programs small; the poison and sabotage rows run them at full size.
small_env() {
  case "$1" in
    gcstress) echo "GCSTRESS_SCALE=1" ;;
    minor_in_full_uaf) echo "N=60000 ROUNDS=8" ;;
  esac
}

# The young window of a program whose live data grows with every round: the collector widens the
# window then, and at full size only three young collections were left.
window_env() {
  case "$1" in
    minor_in_full_uaf) echo "PHEAP_YOUNG=1" ;;
  esac
}

programs=0
for source in "$root"/benchmarks/gates/gc_ratchet/probes/*.ts "$root"/tests/fixtures/gc_stress/*.ts; do
  [ -f "$source" ] || continue
  programs=$((programs + 1))
  name=$(basename "$source" .ts)
  stress=0
  case "$source" in */gc_stress/*) stress=1 ;; esac
  bin="$work/$name$exe"
  small=$(small_env "$name")

  if ! node --expose-gc --experimental-strip-types "$source" > "$work/$name.expected" 2> "$work/$name.node.err"; then
    fail "$name: node failed, so there is no expected output"
    continue
  fi
  expected_small="$work/$name.expected"
  if [ -n "$small" ]; then
    expected_small="$work/$name.expected.small"
    # shellcheck disable=SC2086
    env $small node --expose-gc --experimental-strip-types "$source" > "$expected_small" 2>> "$work/$name.node.err" \
      || { fail "$name: node failed at the small size"; continue; }
  fi
  if ! "$perry" compile "$source" -o "$bin" > "$work/$name.compile.log" 2>&1; then
    fail "$name: does not compile ($(grep -a 'error' "$work/$name.compile.log" | head -1 | cut -c1-160))"
    continue
  fi

  window=$(window_env "$name")

  # shellcheck disable=SC2086
  run_checked "$name verify" verify "$expected_small" "$work/$name.verify.out" "$work/$name.verify.err" 0 \
    -- PHEAP_VERIFY=1 $small "$bin"
  run_checked "$name poison" poison "$work/$name.expected" "$work/$name.poison.out" "$work/$name.poison.err" "$stress" \
    -- PHEAP_POISON=1 $window "$bin"

  if [ "$stress" = 1 ]; then
    run_off "$name off" "$work/$name.expected" "$work/$name.off.out" "$work/$name.off.err" -- "$bin"
  fi

  if [ "$name" = gcstress ]; then
    run_sabotage "$name sabotage nostack (poison)" "$work/$name.expected" "$work/$name.sab.out" "$work/$name.sab.err" \
      -- PHEAP_POISON=1 PHEAP_SABOTAGE=nostack "$bin"
    run_sabotage "$name sabotage remembered (verify)" "$expected_small" "$work/$name.sab.out" "$work/$name.sab.err" \
      -- PHEAP_VERIFY=1 PHEAP_SABOTAGE=remembered $small "$bin"
    run_sabotage "$name sabotage remembered (poison)" "$work/$name.expected" "$work/$name.sab.out" "$work/$name.sab.err" \
      -- PHEAP_POISON=1 PHEAP_SABOTAGE=remembered "$bin"
  fi
done

[ "$programs" -gt 0 ] || fail "no program found under $root"
grep -q 'sabotage nostack' <<< "$summary" || fail "the sabotage rows did not run (tests/fixtures/gc_stress/gcstress.ts is missing)"
finish
