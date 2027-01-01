#!/usr/bin/env bash
# Pinned #8034 production App Route / shared-provider gate for #8036.
#
# What this asserts, on every run: the pinned Next version's UNTOUCHED production webpack
# output compiles to an app-only dylib against separately loaded runtime and
# stdlib provider images, serves through a `dlopen` host, and matches the Node
# production oracle byte-for-byte across 10 cold starts of
# `PERRY_NEXT_ROUTE_VERIFIERS_PER_START` (default 10) 21-request verifier
# passes each — 100 batches by default, #8040's "100-iteration run of the
# 20-way concurrent request batch". Every request must also enter the generated
# `AppRouteRouteModule.handle`: `perry-host.js` wraps it and logs
# `generated handler bypassed routeModule.handle` for any request that reached
# the userland handler another way, and each cold-start log is grepped for that
# line as a hard failure. That signal lives ONLY in the host log — the guard
# throws inside a `.then()` after the response is already sent, so
# `verify.mjs` still exits 0 when it fires (#8161).
#
# #8163: with the old, moving collector ~1-2% of the batches that followed a
# young collection lost a response (`TypeError: value is not a function` in the
# host log, then an empty body in `verify.mjs`). A process reaches its first
# collection only after some passes, hence 10 verifier passes per process.
#
# Odd cold starts are GC stress runs (`scripts/gc/stress.env`): a collection at
# every birth, freed memory poisoned. `PERRY_NEXT_ROUTE_GC_STRESS=0` turns that
# arm off for a normal-only run.
set -euo pipefail
cd "$(dirname "$0")"

NAME="next-app-route"
REPO_ROOT="$(cd ../../../../.. && pwd)"
PERRY_BIN="${PERRY_BIN:-$REPO_ROOT/target/release/perry}"
PORT_BASE="${PERRY_NEXT_ROUTE_PORT:-31836}"
COLD_STARTS="${PERRY_NEXT_ROUTE_COLD_STARTS:-10}"
# Verifier passes per cold start: restart/ABI/parity/bypass-guard coverage
# across N fresh processes. Each 10-pass process runs ~2-3 collections
# (the first lands around pass 3), so this arm is sensitive to per-collection
# bugs — but a fresh process lives permanently in the early/small-heap regime
# and never reaches the grown heap where collections accelerate. Collection
# DEPTH in one process is a different knob (`PERRY_NEXT_ROUTE_WARM_PASSES`,
# #8215); neither substitutes for the other.
VERIFIERS_PER_START="${PERRY_NEXT_ROUTE_VERIFIERS_PER_START:-10}"
if [[ -n "${PERRY_NEXT_ROUTE_BUILD_DIR:-}" ]]; then
  BUILD_DIR="$PERRY_NEXT_ROUTE_BUILD_DIR"
  BUILD_DIR_OWNED=0
  mkdir -p "$BUILD_DIR"
else
  BUILD_DIR="$(mktemp -d)"
  BUILD_DIR_OWNED=1
fi
KEEP_BUILD="${PERRY_NEXT_ROUTE_KEEP_BUILD:-0}"
SERVER_PID=""
TS_CONFIG_BACKUP="$BUILD_DIR/tsconfig.json"

cleanup_server() {
  if [[ -n "$SERVER_PID" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
    kill "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  SERVER_PID=""
}

cleanup() {
  cleanup_server
  if [[ -f "$TS_CONFIG_BACKUP" ]]; then
    cp "$TS_CONFIG_BACKUP" tsconfig.json
  fi
  if [[ "$BUILD_DIR_OWNED" == "1" && "$KEEP_BUILD" != "1" ]]; then
    rm -rf "$BUILD_DIR"
  elif [[ "$KEEP_BUILD" == "1" ]]; then
    echo "  kept build artifacts at $BUILD_DIR"
  fi
}
trap cleanup EXIT

fail() {
  echo "FAIL $NAME — $1"
  [[ -f "$BUILD_DIR/perry-run.log" ]] && tail -80 "$BUILD_DIR/perry-run.log" | sed 's/^/    /'
  exit 1
}

for tool in npm node cargo cc ar nm python3; do
  command -v "$tool" >/dev/null 2>&1 || fail "$tool is not on PATH"
done
for value in "$COLD_STARTS" "$VERIFIERS_PER_START"; do
  [[ "$value" =~ ^[1-9][0-9]*$ ]] || fail "cold starts and verifiers per start must be positive integers (got '$value')"
done
TOTAL_BATCHES=$((COLD_STARTS * VERIFIERS_PER_START))
# `generated handler bypassed` is the routeModule.handle guard in perry-host.js.
# It is a log line, not an exit code: verify.mjs passes even when it fires, so
# the per-cold-start grep below is the only place the guard can fail the run.
FORBIDDEN_DIAGNOSTICS='generated handler bypassed|\[perry-gc\].*SKIPPED|unsettled-await|unimplemented|compatibility[- ]fallback'
[[ -x "$PERRY_BIN" ]] || fail "perry not found at $PERRY_BIN"

case "$(uname -s)" in
  Darwin) SHARED_EXT="dylib" ;;
  Linux) SHARED_EXT="so" ;;
  *) echo "SKIP $NAME — shared-provider host currently requires dlopen and ar"; exit 0 ;;
esac

cp tsconfig.json "$TS_CONFIG_BACKUP"

NEXT_VERSION="$(node -p "require('./package.json').dependencies.next")"
echo "  [1/7] install and production webpack build (Next $NEXT_VERSION)"
npm ci --silent --no-audit --no-fund >"$BUILD_DIR/npm-install.log" 2>&1
INSTALLED_NEXT_VERSION="$(node -p "require('next/package.json').version")"
[[ "$INSTALLED_NEXT_VERSION" == "$NEXT_VERSION" ]] || fail "installed Next $INSTALLED_NEXT_VERSION does not match pin $NEXT_VERSION"
npm run build >"$BUILD_DIR/next-build.log" 2>&1
ROUTE_BUNDLE=".next/server/app/api/benchmark/route.js"
[[ -f "$ROUTE_BUNDLE" ]] || fail "production route bundle was not generated"
grep -q "AppRouteRouteModule" "$ROUTE_BUNDLE" || fail "route bundle lacks AppRouteRouteModule"
grep -qE '\.handle\(' "$ROUTE_BUNDLE" || fail "route bundle lacks routeModule.handle"

echo "  [2/7] exact Node production oracle"
: >"$BUILD_DIR/node-oracle.log"
PORT="$PORT_BASE" npm start >>"$BUILD_DIR/node-oracle.log" 2>&1 &
SERVER_PID=$!
for _ in $(seq 1 100); do
  kill -0 "$SERVER_PID" 2>/dev/null || fail "Node oracle exited during startup"
  if BASE_URL="http://127.0.0.1:$PORT_BASE" node verify.mjs >>"$BUILD_DIR/node-oracle.log" 2>&1; then
    break
  fi
  sleep 0.1
done
grep -q "PASS: 21 production App Route requests" "$BUILD_DIR/node-oracle.log" || fail "Node oracle verifier failed"
cleanup_server

echo "  [3/7] build coherent runtime and stdlib provider archives"
# `--locked` keeps provider/Cargo.lock aligned with the root lock instead of
# silently re-resolving on drift and dirtying the working tree.
CARGO_TARGET_DIR="$BUILD_DIR/provider-target" cargo build \
  --manifest-path provider/Cargo.toml --locked --release \
  -p perry-next-runtime-provider -p perry-next-stdlib-provider \
  >"$BUILD_DIR/provider-build.log" 2>&1
RUNTIME_ARCHIVE="$BUILD_DIR/provider-target/release/libperry_next_runtime_provider.a"
STDLIB_ARCHIVE="$BUILD_DIR/provider-target/release/libperry_next_stdlib_provider.a"
[[ -f "$RUNTIME_ARCHIVE" && -f "$STDLIB_ARCHIVE" ]] || fail "provider archives were not produced"

# perry-stdlib is an rlib dependency of the umbrella archive and therefore
# carries a copy of perry-runtime. Remove only those runtime codegen members;
# the separately loaded runtime image is the single owner of GC/event state.
TRIMMED_STDLIB="$BUILD_DIR/libperry_next_stdlib_provider.trimmed.a"
cp "$STDLIB_ARCHIVE" "$TRIMMED_STDLIB"
while IFS= read -r member; do
  [[ -n "$member" ]] && ar -d "$TRIMMED_STDLIB" "$member"
done < <(ar -t "$TRIMMED_STDLIB" | grep '^perry_runtime-' || true)
# `grep -q` would exit at the first match and SIGPIPE `nm`; under pipefail
# that makes a matching pipeline read as false, so these checks read the whole
# listing instead.
if nm -g "$TRIMMED_STDLIB" 2>/dev/null | grep -E ' [Tt] _?js_gc_init$' >/dev/null; then
  fail "stdlib provider still owns runtime ABI symbols"
fi

echo "  [4/7] link separate provider images and dlopen host"
RUNTIME_IMAGE="$BUILD_DIR/libperry_runtime_provider.$SHARED_EXT"
STDLIB_IMAGE="$BUILD_DIR/libperry_stdlib_provider.$SHARED_EXT"
HOST_BIN="$BUILD_DIR/provider-host"
if [[ "$SHARED_EXT" == "dylib" ]]; then
  mac_libs=(-framework Security -framework CoreFoundation -framework SystemConfiguration -liconv -lresolv -lobjc)
  cc -dynamiclib -Wl,-force_load,"$RUNTIME_ARCHIVE" -Wl,-undefined,dynamic_lookup "${mac_libs[@]}" -o "$RUNTIME_IMAGE"
  cc -dynamiclib -Wl,-force_load,"$TRIMMED_STDLIB" -Wl,-undefined,dynamic_lookup "${mac_libs[@]}" -o "$STDLIB_IMAGE"
else
  linux_libs=(-lm -lpthread -ldl -lssl -lcrypto)
  cc -shared -Wl,--whole-archive "$RUNTIME_ARCHIVE" -Wl,--no-whole-archive -Wl,--allow-shlib-undefined "${linux_libs[@]}" -o "$RUNTIME_IMAGE"
  cc -shared -Wl,--whole-archive "$TRIMMED_STDLIB" -Wl,--no-whole-archive -Wl,--allow-shlib-undefined "${linux_libs[@]}" -o "$STDLIB_IMAGE"
fi
cc provider-host.c -ldl -o "$HOST_BIN"

echo "  [5/7] compile untouched production route handler as app-only dylib"
APP_IMAGE="$BUILD_DIR/next-app.$SHARED_EXT"
PERRY_RUNTIME_DIR="$(dirname "$RUNTIME_ARCHIVE")" \
  "$PERRY_BIN" compile perry-host.js --output-type dylib --no-auto-optimize --no-cache \
  -o "$APP_IMAGE" >"$BUILD_DIR/perry-compile.log" 2>&1 || fail "Perry dylib compile failed"
# The app imports the runtime's GC entry (`js_gc_init_with_layouts`, or
# `js_gc_init`) rather than defining it.
nm -u "$APP_IMAGE" 2>/dev/null | grep -E '_?js_gc_init(_with_layouts)?$' >/dev/null || fail "app dylib unexpectedly embeds the Perry ABI"

PERRY_COMMIT="$(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || echo unknown)"
if command -v shasum >/dev/null 2>&1; then
  PROVIDER_ABI_HASH="$(shasum -a 256 "$RUNTIME_IMAGE" "$STDLIB_IMAGE" | shasum -a 256 | awk '{print $1}')"
else
  PROVIDER_ABI_HASH="$(sha256sum "$RUNTIME_IMAGE" "$STDLIB_IMAGE" | sha256sum | awk '{print $1}')"
fi
echo "  commit=$PERRY_COMMIT next=$INSTALLED_NEXT_VERSION mode=dylib providers=$PROVIDER_ABI_HASH"

run_cold_start() {
  local index="$1"
  local mode="$2"
  local port=$((PORT_BASE + index + 1))
  local log="$BUILD_DIR/perry-${mode}-${index}.log"
  : >"$log"
  local ready_tenths=150
  if [[ "$mode" == "stress" ]]; then
    ready_tenths=6000
    # The list holds words without blanks.
    # shellcheck disable=SC2046
    env $(cat "$REPO_ROOT/scripts/gc/stress.env") \
      PORT="$port" HOSTNAME=127.0.0.1 NODE_ENV=production \
      "$HOST_BIN" "$RUNTIME_IMAGE" "$STDLIB_IMAGE" "$APP_IMAGE" >>"$log" 2>&1 &
  else
    env PORT="$port" HOSTNAME=127.0.0.1 NODE_ENV=production \
      "$HOST_BIN" "$RUNTIME_IMAGE" "$STDLIB_IMAGE" "$APP_IMAGE" >>"$log" 2>&1 &
  fi
  SERVER_PID=$!
  local ready=0
  for _ in $(seq 1 "$ready_tenths"); do
    kill -0 "$SERVER_PID" 2>/dev/null || fail "$mode cold start $index exited during startup"
    if grep -q "PERRY_NEXT_APP_ROUTE_READY" "$log"; then ready=1; break; fi
    sleep 0.1
  done
  [[ "$ready" == "1" ]] || fail "$mode cold start $index did not become ready"

  local verifier label
  for verifier in $(seq 1 "$VERIFIERS_PER_START"); do
    if (( verifier == 1 )); then label="cold"; else label="warm"; fi
    BASE_URL="http://127.0.0.1:$port" node verify.mjs >>"$log" 2>&1 || {
      tail -40 "$log" | sed 's/^/    /'
      fail "$mode cold start $index: $label verifier $verifier/$VERIFIERS_PER_START failed"
    }
  done
  if [[ "$mode" == "stress" ]]; then
    # The server is killed, so it prints no counts; this line comes with the first page a
    # collection freed.
    grep -q '^\[poison\] on: first quarantined page ' "$log" \
      || fail "$mode cold start $index did not collect"
  fi
  if grep -Eiq "$FORBIDDEN_DIAGNOSTICS" "$log"; then
    grep -Ein "$FORBIDDEN_DIAGNOSTICS" "$log" | head -20 | sed 's/^/    /'
    fail "$mode cold start $index emitted a forbidden fallback diagnostic"
  fi
  cleanup_server
}

# One process, many verifier passes — the instrument the cold-start loop is
# structurally blind to (#8163).
#
# `run_cold_start` makes TWO verifier passes per process, and in NORMAL mode two
# passes run **zero collections** — measured, and the reason this arm asserts
# its own collection count below. So the cold-start loop's normal arm cannot
# exercise a holder the collector misses; only its stress arm collects.
#
# The residual #8163 failure is a holder that survives the DEFAULT (unforced)
# collector and costs roughly one broken request per hundred verifier passes in
# a warm process. Two passes cannot see it. Neither can a hundred: at p = 0.01 a
# clean 100-pass run happens ~37% of the time on a KNOWN-BROKEN build, and two
# of five measured 100-pass runs did come back clean while the bug was present.
# A green short run is therefore not evidence, which is exactly the failure mode
# CLAUDE.md warns about — a gate that cannot fail.
#
# So the arm prints the confidence its N actually buys rather than letting any
# green run imply elimination. Rule of three: ~3/p passes to be 95% confident an
# event of rate p is absent.
#
#   PERRY_NEXT_ROUTE_WARM_PASSES=300   # 95% confident vs the measured ~1/100
#   PERRY_NEXT_ROUTE_WARM_PASSES=460   # 99%
#
# Those percentages are a CONSERVATIVE FLOOR, not a model: they assume the ~1/100
# failure is independent per pass, and it is not. The failures track COLLECTIONS,
# and collections accelerate as the heap grows. Measured over one 100-pass run,
# young collections of the old collector landed at passes
#
#   3 5 11 19 28 36 43 49 54 59 64 68 72 76 79 82 86 89 92 94 97 99
#
# — early gaps of 8-9 passes tightening to 2-3 by the end (22 minors in 100
# passes; the growth is #8213's retention). So doubling N more than doubles the
# collections it buys, and the printed confidence understates a long run.
#
# The same arithmetic says what a per-cold-start pass count buys, which is a
# different thing and worth not confusing (`PERRY_NEXT_ROUTE_VERIFIERS_PER_START`,
# if present, drives THAT): a FRESH process reaches its first minor around pass 3
# and its second around pass 5, so ten passes per start is ~2 collections, and ten
# such starts ~20 — genuinely sensitive to a per-collection bug (this residual was
# caught at pass 6 of a 10-pass process, with 2 minors), but always in the
# small-heap regime. One warm process is what reaches the grown-heap regime where
# collections are frequent. Cold starts buy ABI/parity/bypass-guard coverage
# across restarts; the warm soak buys collection depth. Neither substitutes.
#
# OFF by default (0) because a meaningful N is slow — it is the acceptance
# instrument for closing #8163, not a per-run check. It deliberately runs the
# server in NORMAL mode: the stress arm is the one above.
run_warm_soak() {
  local passes="${PERRY_NEXT_ROUTE_WARM_PASSES:-0}"
  [[ "$passes" =~ ^[0-9]+$ ]] || fail "PERRY_NEXT_ROUTE_WARM_PASSES must be a non-negative integer"
  if [[ "$passes" == "0" ]]; then
    echo "  [warm soak] not run (#8163 residual) — set PERRY_NEXT_ROUTE_WARM_PASSES=300 for 95% confidence"
    return 0
  fi

  local port=$((PORT_BASE + 100))
  local log="$BUILD_DIR/perry-warm-soak.log"
  : >"$log"
  echo "  [warm soak] 1 warm process x $passes verifier passes (default GC)"
  env PERRY_GC_LOG=1 PORT="$port" HOSTNAME=127.0.0.1 NODE_ENV=production \
    "$HOST_BIN" "$RUNTIME_IMAGE" "$STDLIB_IMAGE" "$APP_IMAGE" >>"$log" 2>&1 &
  SERVER_PID=$!
  local ready=0
  for _ in $(seq 1 150); do
    kill -0 "$SERVER_PID" 2>/dev/null || fail "warm soak exited during startup"
    if grep -q "PERRY_NEXT_APP_ROUTE_READY" "$log"; then ready=1; break; fi
    sleep 0.1
  done
  [[ "$ready" == "1" ]] || fail "warm soak did not become ready"

  # #8286: CLASSIFY each failing pass from the evidence in the host log, never
  # from the verifier's exit code alone. Two very different things make
  # `verify.mjs` exit non-zero, and the first version of this arm called both
  # of them "#8163 residual":
  #
  #   * the residual — the server returns an EMPTY BODY. The verifier reports
  #     `Unexpected end of JSON input`, and the host log carries
  #     `TypeError: value is not a function` and Next's `E180`.
  #   * a client timeout — `UND_ERR_HEADERS_TIMEOUT`. The server was merely
  #     slow; its log is clean and its answer, when it arrives, is correct.
  #
  # The second happens on its own in the saturated regime this arm exists to
  # reach (#8213: one pass ran 644 copying minors against a steady 84 and 8 of
  # its 21 concurrent requests timed out), so counting exits manufactures false
  # residual reports exactly where the arm is most likely to be used. The arm
  # was written so a GREEN run could not imply more than it proved; its first
  # real failure was the mirror image, a RED verdict that was not true.
  local residual_passes=() timeout_passes=() other_passes=()
  local pass before_lines slice
  for pass in $(seq 1 "$passes"); do
    before_lines="$(wc -l < "$log")"
    if ! BASE_URL="http://127.0.0.1:$port" node verify.mjs >>"$log" 2>&1; then
      # Only the lines this pass appended — the host writes to the same log,
      # so the slice carries both sides of the exchange.
      slice="$(tail -n +$((before_lines + 1)) "$log")"
      if grep -qE 'Unexpected end of JSON input|TypeError: value is not a function|failed to pipe response' <<<"$slice"; then
        residual_passes+=("$pass")
      elif grep -qE 'UND_ERR_[A-Z_]+|HeadersTimeoutError|BodyTimeoutError' <<<"$slice"; then
        timeout_passes+=("$pass(+$(grep -c '^\[gc-log\] kind=' <<<"$slice") collections)")
      else
        other_passes+=("$pass")
      fi
    fi
    kill -0 "$SERVER_PID" 2>/dev/null || fail "warm soak process died at pass $pass"
  done
  cleanup_server

  local collections
  collections="$(grep -c '^\[gc-log\] kind=' "$log" || true)"
  local type_errors
  type_errors="$(grep -c 'TypeError: value is not a function' "$log" || true)"
  echo "  [warm soak] passes=$passes collections=$collections host_type_errors=$type_errors"
  echo "  [warm soak] residual=${#residual_passes[@]} timeout=${#timeout_passes[@]} other=${#other_passes[@]}"

  # A client timeout is NOT this arm's subject and must not fail it — that is
  # #8286, and failing on latency would make the arm unusable in the very
  # regime it exists to reach. It is still reported loudly, with the offending
  # pass's collection count, because a warm server slow enough to blow a
  # default HTTP client timeout is a user-visible failure and belongs to #8213.
  if (( ${#timeout_passes[@]} > 0 )); then
    echo "  [warm soak] NOTE: ${#timeout_passes[@]} pass(es) lost requests to a CLIENT timeout with a clean"
    echo "               host log — a stall, not the residual. See #8213: ${timeout_passes[*]}"
  fi

  # Order matters: an OBSERVED failure is reported even when the liveness
  # counter looks wrong, because a real broken request outranks a complaint
  # about the instrument. Reversing these two once masked a genuine failure
  # behind "exercised nothing" while this arm was being tested.
  if (( ${#residual_passes[@]} > 0 || type_errors > 0 )); then
    fail "warm soak: ${#residual_passes[@]} pass(es) with an empty body [${residual_passes[*]}], $type_errors host TypeError(s) — #8163 residual"
  fi
  if (( ${#other_passes[@]} > 0 )); then
    fail "warm soak: ${#other_passes[@]} pass(es) failed for an UNCLASSIFIED reason [${other_passes[*]}] — read $log; do not assume a cause"
  fi

  # A soak that ran no collections proves nothing about a GC holder, so a clean
  # run must still show that it collected, as the stress arm does.
  (( collections > 0 )) || fail "warm soak ran $passes passes with ZERO collections — it exercised nothing"

  # State what a green run of THIS size does and does not license.
  python3 - "$passes" <<'PY'
import math, sys
n = int(sys.argv[1])
p = 0.01  # measured residual rate: ~1 failing verifier pass in 100
conf = (1.0 - (1.0 - p) ** n) * 100.0
verdict = "sufficient to claim elimination" if conf >= 95.0 else "NOT sufficient — a broken build passes this often"
print(f"  [warm soak] clean at N={n}: {conf:.0f}% confidence the ~1/100 residual is gone ({verdict})")
PY
}

# The GC stress arm is ON by default, on odd cold starts. #8163 is its subject:
# a stale closure reached Next's `Reflect.get` adapter from
# `HEADERS_METHOD_VALUE_CACHE`, and a second one reached the `res.end()` tail
# from `ServerResponse.once_listeners`; both were holders outside the GC heap
# that no root scanner marked. `PERRY_NEXT_ROUTE_GC_STRESS=0` runs the normal
# arm only; it is a knob, not a skip, and never `continue-on-error`.
GC_STRESS="${PERRY_NEXT_ROUTE_GC_STRESS:-1}"
if [[ "$GC_STRESS" == "1" ]]; then
  echo "  [6/7] $COLD_STARTS cold processes (alternating normal / GC stress), $VERIFIERS_PER_START 21-request verifier runs each ($TOTAL_BATCHES batches)"
else
  echo "  [6/7] $COLD_STARTS cold processes, $VERIFIERS_PER_START 21-request verifier runs each ($TOTAL_BATCHES batches)"
  echo "        GC stress arm OFF (PERRY_NEXT_ROUTE_GC_STRESS=0)"
fi
for index in $(seq 0 $((COLD_STARTS - 1))); do
  if [[ "$GC_STRESS" == "1" ]] && (( index % 2 == 1 )); then mode="stress"; else mode="normal"; fi
  run_cold_start "$index" "$mode"
done

run_warm_soak

echo "  [7/7] production AppRouteRouteModule.handle parity complete: $TOTAL_BATCHES verifier batches over $COLD_STARTS cold starts, 0 bypass-guard fires"
if [[ "$GC_STRESS" == "1" ]]; then
  echo "PASS $NAME ($TOTAL_BATCHES batches, with GC stress arm)"
else
  echo "PASS $NAME ($TOTAL_BATCHES batches, GC stress arm not run — PERRY_NEXT_ROUTE_GC_STRESS=0)"
fi
