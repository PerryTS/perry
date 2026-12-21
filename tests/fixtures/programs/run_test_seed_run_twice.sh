#!/bin/bash
# The static seed runs once per agent (SEEDABORT1).
#
# An embedder that sets up an agent's heap runs `js_shape_run_static_seed`
# before its native realm bootstrap allocates; the compiled entry it then
# calls runs the seed again. Under PERRY_SEED_IMAGE_VERIFY the second run
# re-verified the built-in records after the first had keyed the function
# family records, and aborted: "the program's seed image is broken: the
# adopted built-in records differ from the built ones".
#
# Usage:
#   PERRY_BIN=./target/release/perry ./tests/fixtures/programs/run_test_seed_run_twice.sh
#
# Assertions, for a staticlib compiled with PERRY_SEED_IMAGE_VERIFY=1 and
# without it:
#   * primary agent: host seed, then perry_module_init (its own seed call):
#     the module body runs, one builtin-records verify line, no abort;
#   * a second thread's agent: init with the layout image, seed twice: one
#     more verify line, no abort.
set -euo pipefail

case "$(uname -s)" in
    Darwin|Linux) ;;
    *) echo "[seed-twice] SKIP: requires a Linux or macOS C host"; exit 0 ;;
esac

PERRY_BIN="${PERRY_BIN:-./target/release/perry}"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
WORKSPACE_ROOT="$(cd "$SCRIPT_DIR/../../.." && pwd)"
TS_SRC="$WORKSPACE_ROOT/tests/parity/language/module/test_seed_run_twice_staticlib.ts"
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/perry-seed-twice.XXXXXX")"
C_SRC="$WORK_DIR/host.c"
cleanup() { rm -rf "$WORK_DIR"; }
trap cleanup EXIT

cat > "$C_SRC" <<'CHOST'
#include <pthread.h>
#include <stdio.h>
extern const unsigned char perry_program_layout_image_v1[];
extern void js_gc_init_with_layouts(const void *image);
extern void js_shape_run_static_seed(void);
extern void perry_module_init(void);
static void *worker(void *arg) {
    (void)arg;
    js_gc_init_with_layouts(perry_program_layout_image_v1);
    js_shape_run_static_seed();
    js_shape_run_static_seed();
    printf("[host] worker agent seeded twice\n");
    fflush(stdout);
    return NULL;
}
int main(void) {
    js_gc_init_with_layouts(perry_program_layout_image_v1);
    js_shape_run_static_seed();
    perry_module_init();
    printf("[host] primary agent ran its module after the host seed\n");
    fflush(stdout);
    pthread_t t;
    if (pthread_create(&t, NULL, worker, NULL) != 0 || pthread_join(t, NULL) != 0) {
        fprintf(stderr, "[host] FAIL: worker thread\n");
        return 2;
    }
    return 0;
}
CHOST

cd "$WORKSPACE_ROOT"
if [[ ! -x "$PERRY_BIN" ]]; then
    echo "FAIL: perry binary not found at $PERRY_BIN" >&2
    exit 1
fi

fail=0
for verify in 1 0; do
    LIB="$WORK_DIR/v$verify/libseedtwice.a"
    mkdir -p "$WORK_DIR/v$verify"
    echo "[seed-twice] PERRY_SEED_IMAGE_VERIFY=$verify: compiling staticlib..."
    if [[ $verify == 1 ]]; then
        PERRY_ALLOW_PERRY_FEATURES=1 PERRY_SEED_IMAGE_VERIFY=1 "$PERRY_BIN" "$TS_SRC" -o "$LIB" --output-type staticlib >/dev/null
    else
        env -u PERRY_SEED_IMAGE_VERIFY PERRY_ALLOW_PERRY_FEATURES=1 "$PERRY_BIN" "$TS_SRC" -o "$LIB" --output-type staticlib >/dev/null
    fi
    MANIFEST="${LIB%.a}.linkdeps.json"
    LINK_INPUTS=()
    while IFS= read -r arg; do
        LINK_INPUTS+=("$arg")
    done < <(python3 - "$MANIFEST" <<'PY'
import json, sys
m = json.load(open(sys.argv[1]))
print(m["archive"], *m["link_objects"], *(a["path"] for a in m["link_archives"]), *m["link_args"], sep="\n")
PY
)
    cc -o "$WORK_DIR/v$verify/host" "$C_SRC" "${LINK_INPUTS[@]}" -lpthread
    set +e
    OUTPUT="$("$WORK_DIR/v$verify/host" 2>&1)"
    rc=$?
    set -e
    echo "$OUTPUT" | sed 's/^/    /'
    want_verify=0
    [[ $verify == 1 ]] && want_verify=2
    got_verify=$(grep -c "perry-builtin-records: verified (" <<<"$OUTPUT" || true)
    if [[ $rc != 0 ]]; then
        echo "[seed-twice] FAIL (verify=$verify): host exited $rc"; fail=1
    fi
    if [[ "$OUTPUT" == *"seed image is broken"* ]]; then
        echo "[seed-twice] FAIL (verify=$verify): a second seed run broke the seed image"; fail=1
    fi
    if [[ "$OUTPUT" != *'[ts] seed twice: {"x":1,"y":2} 41 extended'* ]]; then
        echo "[seed-twice] FAIL (verify=$verify): the module body did not run"; fail=1
    fi
    if [[ "$OUTPUT" != *"[host] worker agent seeded twice"* ]]; then
        echo "[seed-twice] FAIL (verify=$verify): the worker agent did not finish"; fail=1
    fi
    if [[ $got_verify != "$want_verify" ]]; then
        echo "[seed-twice] FAIL (verify=$verify): $got_verify builtin-records verify lines, want $want_verify (one per agent)"; fail=1
    fi
done

if [[ $fail -eq 0 ]]; then
    echo "[seed-twice] PASS"
    exit 0
fi
exit 1
