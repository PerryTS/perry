#!/usr/bin/env python3
"""Runnable controls for runtime claim reports, copies and compile-time coverage."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess

FIELDS = {"marker", "module", "byte_offset", "key", "verdict", "predicate",
          "proven_receivers", "observed_receiver", "observed_member",
          "observed_callee", "copy", "compile_sha"}


def no_duplicates(pairs):
    result = {}
    for key, value in pairs:
        assert key not in result, f"duplicate JSON field: {key}"
        result[key] = value
    return result


def run(args, **kw):
    return subprocess.run(args, timeout=300, capture_output=True, **kw)


def report(observed):
    assert observed.returncode == 86, (observed.returncode, observed.stdout, observed.stderr)
    lines = observed.stderr.splitlines()
    assert len(lines) == 1, lines
    value = json.loads(lines[0], object_pairs_hook=no_duplicates)
    assert FIELDS <= value.keys() and value["marker"] == "PERRY_FALSE_PROOF", value
    assert value["copy"]["lowered"] and re.fullmatch(r"[0-9a-f]{40}", value["compile_sha"]), value
    return value


class Arms:
    """The arms of the run. Every arm is registered before the first one runs;
    one that fails is recorded and the next one runs. The run is green only
    when every registered arm ran and passed."""

    def __init__(self):
        self.bodies = {}
        self.red = {}
        self.passed = []

    def add(self, name, *args):
        """Register the decorated function, called with `args`, as arm `name`."""
        def register(body):
            assert name not in self.bodies, f"duplicate arm: {name}"
            self.bodies[name] = lambda: body(*args)
            return body
        return register

    def unavailable(self, name, why):
        """An arm this run cannot make: it is red, not skipped."""
        def missing():
            raise AssertionError(f"not run: {why}")
        self.add(name)(missing)

    def run(self):
        for name, body in self.bodies.items():
            try:
                body()
            except Exception as red:
                text = " ".join(f"{type(red).__name__}: {red}".split())
                self.red[name] = text
                print(f"RED {name}: {text[:600]}", flush=True)
            else:
                self.passed.append(name)

    def finish(self):
        """Print the list and give the exit code."""
        for name in self.bodies:
            if name not in self.red and name not in self.passed:
                self.red[name] = "not run"
        print(f"{len(self.passed)} of {len(self.bodies)} arms passed, {len(self.red)} red")
        for name, text in self.red.items():
            print(f"  red: {name}: {text[:160]}")
        return 1 if self.red or not self.bodies else 0


def main():
    parser = argparse.ArgumentParser(__doc__)
    parser.add_argument("--perry", type=Path, required=True)
    parser.add_argument("--node", default="node")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--canonnum-runtime", type=Path,
                        help="target/release of a runtime built with PERRY_FACTS_SABOTAGE=canonnum "
                             "(tests/integration/facts/canonnum_runtime.sh); without it the arms that need it are red")
    args = parser.parse_args()
    args.perry = args.perry.resolve()
    args.out = args.out.resolve()
    args.out.mkdir(parents=True, exist_ok=True)
    fixtures = Path(__file__).resolve().parent / "fixtures/claims"
    native = fixtures / "native-escape"
    env = dict(os.environ, PERRY_VERIFY_FACTS="1", PERRY_NO_CACHE="1",
               PERRY_DISABLE_BUILD_CACHE="1", PERRY_NO_LINK_CACHE="1", PERRY_NO_ARCHIVE_CACHE="1",
               PERRY_ALLOW_PERRY_FEATURES="1", PERRY_CONTRACTS_REPORT="1")
    env.pop("PERRY_FACTS_SABOTAGE", None)
    arms = Arms()
    results = []

    def save(name, **values):
        results.append(dict(name=name, **values))
        (args.out / "results.json").write_text(json.dumps(results, indent=2) + "\n")

    compiled_sources = set()

    def compile_(source, name, **overrides):
        compiled_sources.add(source)
        exe = args.out / name
        e = dict(env, **overrides)
        compiled = run([str(args.perry), "compile", "--cache-dir", str(args.out / "cache"),
                        str(source), "-o", str(exe)], env=e)
        (args.out / (name + ".compile")).write_bytes(compiled.stdout + compiled.stderr)
        assert compiled.returncode == 0, (name, compiled.stderr)
        return exe, e

    def observe(exe, e, *argv):
        value = run([str(exe), *argv], env=e)
        suffix = "-" + "-".join(argv) if argv else ""
        (args.out / (exe.name + suffix + ".stdout")).write_bytes(value.stdout)
        (args.out / (exe.name + suffix + ".stderr")).write_bytes(value.stderr)
        return value

    def oracle(source, *argv):
        value = run([args.node, "--expose-gc", "--experimental-strip-types", str(source), *argv])
        assert value.returncode == 0, value.stderr
        return value.stdout

    @arms.add("native-escape-addon")
    def native_escape_addon():
        built = run(["cc", "-shared", "-fPIC", str(native / "invoke.c"), "-o", str(native / "invoke.node")])
        assert built.returncode == 0, built.stderr

    # Each activation arm turns off every route the one transfer that
    # reaches the body activates it by: a call binds its arguments ("call")
    # and its receiver ("this"), and a summarized callee's run for the call,
    # the accessor read or the escape ("instance", wpfacts summary/bind.rs).
    for name, wrong_claim in json.loads((fixtures / "cases.json").read_text()).items():
        source = (native if name == "activation-escape" else fixtures) / (name + ".ts")
        for claim in ["", wrong_claim]:
            arm = name + ("-false" if claim else "-correct")
            @arms.add(arm, arm, source, claim)
            def claim_arm(arm, source, claim):
                exe, e = compile_(source, arm, PERRY_FACTS_SABOTAGE=claim)
                observed = observe(exe, e)
                if claim:
                    value = report(observed)
                    assert value["key"] == "<entry>" and value["observed_receiver"] is None, value
                    assert b"BODY:" not in observed.stdout, observed.stdout
                else:
                    assert observed.returncode == 0 and observed.stdout == oracle(source), observed
                save(arm, status=observed.returncode)

    # family_reach (check mode's family claim). Its witnesses exist only in
    # the instrumented runtime variant, which PERRY_GC_INSTRUMENTS=1 links.
    runtime_dir = Path(os.environ.get("PERRY_RUNTIME_DIR", str(args.perry.parent)))
    if (runtime_dir / "libperry_runtime_instr.a").exists():
        instr = dict(PERRY_GC_INSTRUMENTS="1")
        # `aborts`: the family's install follows the fact (the byte cells do,
        # `PERRY_FACTS_FAMILY_LINK`), and the program creates a value of it:
        # without the witnesses the sabotaged `never` leaves the family out
        # of the link, and the birth must abort, not answer.
        for name, family, observed_text, aborts in [
            ("family-bytes-negative", "typedarray", "a byte cell is born", True),
            ("family-bytes-arrive-negative", "typedarray", "a byte cell is born", True),
            ("family-bytes-dispatch-negative", "byte_dispatch", "a byte cell is born", True),
            ("family-bytes-observe-negative", "typedarray", "is observed", False),
            ("family-bytes-poolsize-negative", "typedarray", "is observed", False),
            ("family-regex-negative", "regex_engine", "a RegExp is born", False),
        ]:
            @arms.add(name, name, family, observed_text, aborts)
            def family_arm(name, family, observed_text, aborts):
                source = fixtures / (name + ".ts")
                expected = oracle(source)
                exe, e = compile_(source, name + "-correct", **instr)
                observed = observe(exe, e)
                assert observed.returncode == 0 and observed.stdout == expected, observed
                dump = args.out / (name + ".facts")
                exe, e = compile_(source, name + "-false", PERRY_FACTS_SABOTAGE="famreach:" + family,
                                  PERRY_FACTS_DUMP=str(dump), **instr)
                assert f"# family_reach {family} never reason=none" in dump.read_text(), name
                value = report(observe(exe, e))
                assert value["verdict"] == "family" and value["predicate"] == "family", value
                member = value["observed_member"] or ""
                assert observed_text in member, value
                assert member.startswith(family + ": ") or value["expectation"] == family, value
                # Without the instrumented variant check mode makes no claim.
                # The link decision still reads the fact: a family the detector
                # selected (these programs name it) that the fact says is never
                # used is left out, and a value of it that is created anyway
                # aborts at the birth (no answer, no rc 0); one that is only
                # observed, or whose install the detector still decides, runs as
                # before.
                exe, e = compile_(source, name + "-default", PERRY_FACTS_SABOTAGE="famreach:" + family)
                observed = observe(exe, e)
                if aborts:
                    assert observed.returncode not in (0, 86), observed
                    assert observed.stdout == b"", observed
                    # The message names the byte cells' family, whichever of
                    # their two groups is claimed.
                    named = "typedarray" if family == "byte_dispatch" else family
                    assert b"family_reach" in observed.stderr and named.encode() in observed.stderr, observed
                else:
                    assert observed.returncode == 0 and observed.stdout == expected, observed
                # With the link switch off the sabotaged fact has no consumer.
                exe, e = compile_(source, name + "-nolink", PERRY_FACTS_SABOTAGE="famreach:" + family,
                                  PERRY_FACTS_FAMILY_LINK="0")
                observed = observe(exe, e)
                assert observed.returncode == 0 and observed.stdout == expected, observed
                save(name, status=86, default="aborts" if aborts else "runs")
        for name, verdict in [("family-bytes-scratch", "never"), ("family-bytes-unwalked", "live"),
                              ("family-bytes-write-encoding", "never")]:
            @arms.add(name, name, verdict)
            def family_verdict_arm(name, verdict):
                source = fixtures / (name + ".ts")
                dump = args.out / (name + ".facts")
                exe, e = compile_(source, name, PERRY_FACTS_DUMP=str(dump), **instr)
                assert f"# family_reach typedarray {verdict} " in dump.read_text(), name
                observed = observe(exe, e)
                if name == "family-bytes-unwalked" and observed.returncode == 86:
                    # The spread callback is a call edge the activation reach
                    # does not see yet: its own claim ("inactive body") reports.
                    # The family claim does not: the text made the family live.
                    assert report(observed)["verdict"] == "Activation", observed
                else:
                    assert observed.returncode == 0 and observed.stdout == oracle(source), observed
                save(name, status=observed.returncode)
        # The link decision only removes. A program whose family is never
        # links neither group of the byte cells, whether the detector
        # matched its text or not. A comparator sort's two scratch cells
        # are no values and run there.
        @arms.add("family-bytes-scratch-default")
        def family_scratch_default():
            source = fixtures / "family-bytes-scratch.ts"
            exe, e = compile_(source, "family-bytes-scratch-default", PERRY_KEEP_SYMBOLS="1")
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == oracle(source), observed
            symbols = run(["nm", str(exe)]).stdout
            assert b"js_runtime_install_typedarray" not in symbols, "the typed-array group is linked"
            assert b"js_runtime_install_byte_dispatch" not in symbols, "the byte methods are linked"
            save("family-bytes-scratch-default", status=observed.returncode)
        # A program the detector matches by a name (`class CommandBuffer`)
        # and the fact says never creates a byte cell: the install is left
        # out and the image claims the family; with the switch off the
        # detector's install is back and nothing is claimed.
        @arms.add("family-bytes-detector-only")
        def family_detector_only():
            source = fixtures / "family-bytes-detector-only.ts"
            expected = oracle(source)
            exe, e = compile_(source, "family-bytes-detector-only", PERRY_KEEP_SYMBOLS="1")
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == expected, observed
            symbols = run(["nm", str(exe)]).stdout
            assert b"js_runtime_families_never" in symbols, "the image makes the family claim"
            assert b"js_runtime_install_typedarray" not in symbols, "the typed-array group is linked"
            removed = exe.stat().st_size
            exe, e = compile_(source, "family-bytes-detector-only-nolink", PERRY_KEEP_SYMBOLS="1",
                              PERRY_FACTS_FAMILY_LINK="0")
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == expected, observed
            symbols = run(["nm", str(exe)]).stdout
            assert b"js_runtime_install_typedarray" in symbols, "the detector no longer selects the group"
            assert b"js_runtime_install_byte_dispatch" in symbols, "a native build selects the byte methods"
            assert b"js_runtime_families_never" not in symbols, "a claim with the switch off"
            assert removed < exe.stat().st_size, (removed, exe.stat().st_size)
            save("family-bytes-detector-only", status=0, bytes_removed=exe.stat().st_size - removed)
        # `full`: the install follows the fact both ways. A program the
        # detector misses (constructors through constant computed keys) links
        # the group and answers like node.
        @arms.add("family-bytes-link-full")
        def family_link_full():
            source = fixtures / "family-bytes-link-full.ts"
            exe, e = compile_(source, "family-bytes-link-full", PERRY_KEEP_SYMBOLS="1",
                              PERRY_FACTS_FAMILY_LINK="full")
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == oracle(source), observed
            assert b"js_runtime_install_typedarray" in run(["nm", str(exe)]).stdout
            save("family-bytes-link-full", status=observed.returncode)
    else:
        arms.unavailable("family-claims", f"no instrumented runtime variant in {runtime_dir}")

    for source in sorted(fixtures.glob("existing-*.ts")):
        @arms.add(source.stem, source)
        def existing_arm(source):
            exe, e = compile_(source, source.stem)
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == oracle(source), observed
            save(source.stem, status=0, fixed_on_main=True)

    for name, wrong_claim, predicate in [
        ("receiver-negative", "unchecked", "F4 receiver set"),
        ("kind-negative", "kind:Box.v=num", "F2 kind"),
        ("int32-negative", "range", "int32 input"),
        ("int32-compare-negative", "range", "int32 input"),
        ("arrlen-negative", "arrlen", "array constant length"),
        ("element-read-negative", "arrlen", "proven element read"),
        ("element-read-sparse-birth", "densebirth", "proven element read"),
        ("array-floor-negative", "arrfloor", "proven element read"),
        ("array-append-negative", "arrappend", "int32 input"),
        ("array-cap-negative", "arrcap", "proven element read"),
        ("array-fwd-negative", "arrfwd", "proven element read"),
        ("array-dense-negative", "arrdense", "array rep"),
        ("array-elem-negative", "arrelem", "array rep"),
        ("array-store-negative", "arrelem", "array rep"),
        ("rep-default-negative", "arrelem", "array rep"),
        ("slice-birth-negative", "slicebirth", "array rep"),
        ("inbounds-store-negative", "inbounds", "array rep"),
        ("inbounds-read-negative", "inread", "array rep"),
        # A false "no hole" claim made at its source (not at a store) is
        # reported where the for-of reads the slot.
        ("forof-hole-negative", "nohole", "array rep"),
        ("forof-dense-birth-negative", "arrdense", "array rep"),
        ("array-lazy-negative", "arrlazy", "array rep"),
        ("array-front-negative", "arrfront", "array rep"),
        ("const-array-negative", "arrconst", "constant array"),
        ("array-field-negative", "arrfield", "array rep"),
        ("array-b1-negative", "arrb1", "array rep"),
        ("range-sum-negative", "exactrule", "array rep"),
        ("leaving-write-negative", "leavingwrite", "array rep"),
        ("narrowelse-negative", "narrowelse", "array rep"),
        ("array-base-negative", "arrbase", "array rep"),
        ("array-base-admit-negative", "arrbaseadm", "array rep"),
        ("fn-base-admit-negative", "fnbaseadm", "array rep"),
        ("walk-fixed-negative", "walkfixed", "array rep"),
        ("unsigned-bound-negative", "unsignedbound", "unsigned bound"),
        ("key-sign-negative", "keysign", "key sign"),
        ("wide-key-negative", "widekey", "wide key"),
        ("boolean-negative", "bools", "boolean"),
        ("held-length-negative", "heldlen", "held length"),
        # `instlit` alone is sound since R-OBS-BIRTH (the shared birth slot
        # observes every instance's birth); `sharedalone` turns both off.
        ("instance-literal-negative", "sharedalone", "array constant length"),
        ("named-length-negative", "namedlen", "named length"),
        ("quiet-sites-negative", "quiet", "quiet sites"),
        ("quiet-strings-negative", "quiet-strings", "quiet sites"),
        ("typed-array-site-negative", "tasite", "method site"),
        ("array-site-negative", "arraysite", "method site"),
        ("collection-site-negative", "collsite", "method site"),
        # VFRECV1: a direct method call checks its receiver and callee at
        # the call: a null, a Number and another class's instance.
        ("method-call-null-negative", "methodcall-wrong", "proven method call"),
        ("method-call-number-negative", "methodcall-wrong", "proven method call"),
        ("method-call-class-negative", "methodcall-wrong", "proven method call"),
        # VFSUITE1: a direct getter / setter call checks its receiver and
        # the accessor's body at the call: a null receiver of a getter and
        # of a setter.
        ("accessor-get-null-negative", "accessorcall-wrong", "proven accessor call"),
        ("accessor-set-null-negative", "accessorcall-wrong", "proven accessor call"),
        ("number-call-negative", "numbercall", "numeric result"),
        ("number-call-direct-negative", "numbercall", "numeric result"),
        ("field-read-call-negative", "fieldreadcall", "field read call"),
        ("array-undef-negative", "arrundef", "element floor"),
        ("const-number-negative", "constnum", "constant number"),
        # An indexed-owner region runs in a check build and checks each
        # claim of a proven owner it relies on: extents, brand, separation
        # and the `length` accessor.
        ("owner-extent-negative", "tabirthlen", "indexed minimum extent"),
        ("owner-exact-negative", "ownerexact", "indexed exact extent"),
        ("owner-brand-negative", "ownerkind", "indexed owner brand"),
        ("owner-separation-negative", "ownersep", "indexed separation"),
        ("owner-metadata-negative", "ownermeta", "indexed metadata"),
        ("owner-own-length-negative", "ownermeta", "indexed metadata"),
        ("owner-prototype-negative", "ownermeta", "indexed metadata"),
        ("signature-negative", "signature", "signature"),
        ("map-values-negative", "mapvals", "signature"),
        ("signature-escape-negative", "signature-escape", "signature"),
        ("signature-range-negative", "signature-range", "signature"),
        ("signed-index-negative", "signature-range", "signature"),
        ("local-range-negative", "localrange", "int32 input"),
        ("int32-read-negative", "int32read", "int32 input"),
        ("int-product-negative", "intprod", "int32 input"),
        # The int32 claim is witnessed on every binding shape: a `const`
        # read once (an F64 local with the collectors' i32 slot), and the
        # facts' I32 slot in module init, a closure and a static method.
        ("int32-const-negative", "range", "int32 input"),
        ("int32-init-negative", "range", "int32 input"),
        ("int32-closure-negative", "range", "int32 input"),
        # An exact integer sum past int32, in a function body.
        ("int32-exact-let-negative", "range", "int32 input"),
        ("undef-number-negative", "undefnum", "canonical number"),
        # A parameter the body writes is a proven `let`: the claim is
        # checked at the entry and at each store.
        ("number-param-write-negative", "numinput", "number input"),
        ("number-param-entry-negative", "numinput", "number input"),
        ("rest-field-negative", "restfield", "field rep"),
        ("rest-field-zero-negative", "restfield", "field rep"),
        ("rest-elem-negative", "restelem", "array rep"),
        ("rest-default-negative", "restelem", "array rep"),
        ("rest-raw-negative", "restraw", "array rep"),
        ("rest-lane-negative", "restlane", "field rep"),
        ("rest-lane-raw-negative", "restlaneraw", "field rep"),
        ("rest-held-negative", "restheld", "field read call"),
        ("rest-rep-negative", "restrep", "array rep"),
        ("rest-cap-negative", "restcap", "array rep"),
        ("rest-push-negative", "restpush", "array rep"),
        ("fill-birth-negative", "fillbirth", "array rep"),
        ("zero-sign-negative", "zerosign", "zero sign"),
        ("zero-sign-elem-negative", "zerosign", "zero sign"),
        # VFZERO1: an absorb claim (a pass-through operation's result is
        # never -0 over a tolerated operand) is tested where it runs; a
        # never -0 claim on a typed slot is tested per slot.
        ("zero-sign-top-call-negative", "zerosign-top", "zero sign"),
        ("zero-sign-top-field-negative", "zerosign-top", "zero sign"),
        ("zero-sign-nz-arg-negative", "zerosign-nz", "signature"),
        ("zero-sign-nz-ret-negative", "zerosign-nz", "signature"),
        ("zero-sign-nz-local-negative", "zerosign-nz", "int32 input"),
        # The same claims where the operation is an exact integer chain past
        # int32 (R-EXACT-SUM): one converted operand, and two.
        ("zero-sign-exact-negative", "zerosign-nz", "zero sign"),
        ("zero-sign-exact-sum-negative", "zerosign-nz", "zero sign"),
        # A `Math.min`/`max` nested in an integer chain, whose operands no
        # `lower_expr` tests: past int32, below a compare, and in int32.
        ("zero-sign-sel-exact-negative", "zerosign", "zero sign"),
        ("zero-sign-sel-sum-negative", "zerosign", "zero sign"),
        ("zero-sign-sel-i32-negative", "zerosign", "zero sign"),
        ("birth-image-negative", "birthimage", "birth image"),
        ("string-call-negative", "stringcall", "call kinds"),
        ("loop-trip-negative", "looptrip", "loop trip bound"),
        # A read the facts call absent is the constant `undefined`: check mode
        # asks the receiver and its chain for the key.
        ("absent-key-negative", "absentkey", "absent key"),
        # An absent index a builtin reads by Get alone reaches the callback.
        ("absent-index-negative", "noabsent", "number input"),
        # A `slice` copies its receiver's holes.
        ("slice-hole-negative", "slicehole", "array rep"),
        # Activation reach, members on a built-in prototype (class H): the
        # arm turns the rule off, and the body the program enters through
        # the member reports "inactive body".
        ("reach-proto-accessor-negative", "noreachprotoaccessors", "inactive body"),
        # A getter only a specification step reads: Get(C, "prototype") of
        # `instanceof`, @@isConcatSpreadable of a `concat` argument.
        ("inst-prototype-negative", "noinstproto", "inactive body"),
        ("concat-spreadable-negative", "noconcatget", "inactive body"),
    ]:
        source = fixtures / (name + ".ts")
        # The array arms written before PR-B (DESIGN-p4l1) test the
        # element-read and int32 witnesses. With `Rep::Arr` on, the array
        # rep witness reports the same false length first, so these arms
        # run with it off to reach the witness each was written for.
        older_array_arm = wrong_claim in ("arrlen", "densebirth", "arrfloor", "arrappend", "arrcap", "arrfwd")
        extra = {"PERRY_FACTS_ARRAY_REPS": "0"} if older_array_arm else {}
        # I32 at rest (PR B): a cell array the sabotaged tolerance makes I32 is
        # stored at rest, and the at-rest store witness reports the -0 first
        # ("array rep"); the arm runs with B off to reach the sign witness.
        if name == "zero-sign-elem-negative":
            extra = {"PERRY_REST_ELEMS": "0"}
        for claim in ["", wrong_claim]:
            arm = name + ("-false" if claim else "-correct")
            @arms.add(arm, arm, source, claim, predicate, extra)
            def claim_arm(arm, source, claim, predicate, extra):
                exe, e = compile_(source, arm, PERRY_FACTS_SABOTAGE=claim, **extra)
                observed = observe(exe, e)
                if claim:
                    value = report(observed)
                    assert value["predicate"] == predicate, value
                else:
                    assert observed.returncode == 0 and observed.stdout == oracle(source), observed
                save(arm, status=observed.returncode)

    # Class H, held rows (TESTRULE1 B2): without the realm table's `held`
    # rows the store onto `Temporal.Duration.prototype` still reaches the
    # body: the prototype is the realm's native object, and a store there
    # escapes the value (E20). `noreachheldkeys` opens no hole any more;
    # the program runs as Node runs it with the rule on and off.
    source = fixtures / "reach-held-keys-negative.ts"
    for arm, claim in [("reach-held-keys-correct", ""), ("reach-held-keys-off", "noreachheldkeys")]:
        @arms.add(arm, arm, source, claim)
        def held_keys_arm(arm, source, claim):
            exe, e = compile_(source, arm, PERRY_FACTS_SABOTAGE=claim)
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == oracle(source), (arm, observed)
            save(arm, status=observed.returncode)

    # A plain-async step's value parameter holds the reason of a rejected
    # await, and the facts must claim nothing about it that the reason is not.
    # The negative control for this is the unit test with sabotage
    # `stepreason` (perry-wpfacts, tests/step_reason.rs).
    @arms.add("step-reason")
    def step_reason_arm():
        source = fixtures / "step-reason-negative.ts"
        exe, e = compile_(source, "step-reason")
        observed = observe(exe, e)
        assert observed.returncode == 0 and observed.stdout == oracle(source), observed
        save("step-reason", status=observed.returncode)

    # Value records (VR-2): check mode keeps records on and
    # claims every instance of an admitted template at birth; the facts say
    # its identity is never compared, so a compiled identity compare that
    # sees a claimed operand reports "value record identity".
    # VR-3a: a record binding is its fields, and every other use takes a
    # materialized copy, claimed in check mode: a store into a copy reports
    # "value record mutation".
    for name, wrong_claim, predicate in [
        ("vr-ident-negative", "vrident", "value record identity"),
        ("vr-switch-negative", "vrswitch", "value record identity"),
        ("vr-inline-negative", "vrinline", "value record identity"),
        ("vr-write-negative", "vrwrite", "value record mutation"),
        # VR-3b: a record crosses a typed call as its lanes; a call that is
        # no typed call would hand a copy to the callee's boxed entry, which
        # reports "value record boxed entry".
        ("vr-untyped-negative", "vruntyped", "value record boxed entry"),
        # VR-4b: a record array is touched only by its intrinsics, whose
        # receiver holds nothing else; a body that also serves another
        # Array reports "value record array" at the intrinsic.
        ("vr-arrjoin-negative", "vrarrjoin", "value record array"),
    ]:
        source = fixtures / (name + ".ts")
        for claim in ["", wrong_claim]:
            arm = name + ("-false" if claim else "-correct")
            @arms.add(arm, arm, source, claim, predicate)
            def claim_arm(arm, source, claim, predicate):
                exe, e = compile_(source, arm, PERRY_FACTS_SABOTAGE=claim, PERRY_FACTS_VALUE_RECORDS="1")
                observed = observe(exe, e)
                if claim:
                    value = report(observed)
                    assert value["predicate"] == predicate, value
                else:
                    assert observed.returncode == 0 and observed.stdout == oracle(source), observed
                save(arm, status=observed.returncode)

    # P3 B1 (REVIEW-p3 D4): this arm sabotages the
    # RUNTIME, not the facts. `js_math_round` built with
    # PERRY_FACTS_SABOTAGE=canonnum returns an INT32-boxed word, and the
    # canonical-number witness must report it with rc 86 exactly.
    @arms.add("canonical-number-negative-correct")
    def canonical_number_correct():
        source = fixtures / "canonical-number-negative.ts"
        exe, e = compile_(source, "canonical-number-negative-correct")
        observed = observe(exe, e)
        assert observed.returncode == 0 and observed.stdout == oracle(source), observed
        save("canonical-number-negative-correct", status=0)
    source = fixtures / "canonical-number-negative.ts"
    if args.canonnum_runtime:
        runtime = str(args.canonnum_runtime.resolve())
        @arms.add("canonical-number-negative-false", source, runtime)
        def canonical_number_false(source, runtime):
            # The INT32-boxed word is stored into an F64 array first, so with
            # array reps on (#14390) the array rep witness reports it before any
            # consumer reads it. The arm runs with them off, like the older array
            # arms, to reach the canonical-number witness at the element's
            # consumers; the default run keeps the array rep witness's report.
            exe, e = compile_(source, "canonical-number-negative-false", PERRY_RUNTIME_DIR=runtime,
                              PERRY_FACTS_ARRAY_REPS="0")
            value = report(observe(exe, e))
            assert value["predicate"] == "canonical number", value
            save("canonical-number-negative-false", status=86)
        @arms.add("canonical-number-negative-false-array-rep", source, runtime)
        def canonical_number_false_array_rep(source, runtime):
            exe, e = compile_(source, "canonical-number-negative-false-array-rep",
                              PERRY_RUNTIME_DIR=runtime)
            value = report(observe(exe, e))
            assert value["predicate"] == "array rep", value
            save("canonical-number-negative-false-array-rep", status=86)
    else:
        arms.unavailable("canonical-number-negative-false", "no --canonnum-runtime")
        arms.unavailable("canonical-number-negative-false-array-rep", "no --canonnum-runtime")

    # P3 B4b: a birth stores a proven Number into a raw f64 lane with no
    # number test. The same runtime sabotage hands the birth an INT32-tagged
    # word; the canonical-number witness at the birth reports it, and with
    # the consumer off (`PERRY_FACTS_NUMBER_BIRTHS=0`) the birth's own test
    # sends the word to the ordinary constructor, so nothing is claimed.
    @arms.add("number-birth-negative-correct")
    def number_birth_correct():
        source = fixtures / "number-birth-negative.ts"
        exe, e = compile_(source, "number-birth-negative-correct")
        observed = observe(exe, e)
        assert observed.returncode == 0 and observed.stdout == oracle(source), observed
        save("number-birth-negative-correct", status=0)
    source = fixtures / "number-birth-negative.ts"
    if args.canonnum_runtime:
        runtime = str(args.canonnum_runtime.resolve())
        @arms.add("number-birth-negative-false", source, runtime)
        def number_birth_false(source, runtime):
            exe, e = compile_(source, "number-birth-negative-false", PERRY_RUNTIME_DIR=runtime)
            value = report(observe(exe, e))
            assert value["predicate"] == "canonical number", value
            assert "birth lane" in value["expectation"], value
            save("number-birth-negative-false", status=86)
    else:
        arms.unavailable("number-birth-negative-false", "no --canonnum-runtime")

    # An interval rule's bounds are those of doubles (`model::range`): the
    # repro of the false int32 claim is right and unreported, and the rule
    # before it (`PERRY_FACTS_INT_BOUNDS=0`: a product past 2^60 is the empty
    # interval) is a false proof the int32 witness reports.
    @arms.add("int-bounds-negative")
    def int_bounds():
        source = fixtures / "int-bounds-negative.ts"
        exe, e = compile_(source, "int-bounds-negative-correct")
        observed = observe(exe, e)
        assert observed.returncode == 0 and observed.stdout == oracle(source), observed
        save("int-bounds-negative-correct", status=0)
        exe, e = compile_(source, "int-bounds-negative-false", PERRY_FACTS_INT_BOUNDS="0")
        value = report(observe(exe, e))
        assert value["predicate"] == "int32 input", value
        save("int-bounds-negative-false", status=86)

    @arms.add("parallel-bodies")
    def parallel_bodies():
        source = fixtures / "parallel-bodies.ts"
        exe, e = compile_(source, "parallel-bodies")
        observed = observe(exe, e)
        assert observed.returncode == 0 and observed.stdout == oracle(source), observed
        inventory = [json.loads(line) for line in Path(str(exe) + ".facts.jsonl").read_text().splitlines() if line]
        assert any(row.get("check") and row.get("emitted_checks") for row in inventory), inventory
        save("parallel-bodies", status=0)

    # Two-phase realm (the default; `PERRY_REALM_TWO_PHASE=0` is off): a slot phase B binds is born
    # holding the poison word in check mode. With the compiler told to read
    # the phase-B name `Intl` through the core entry, the read's shape site
    # hits an unbound slot and the check after it reports; the unchanged
    # compiler reads it through the full entry and the program equals node.
    @arms.add("realm-phase")
    def realm_phase():
        source = fixtures / "realm-phase-negative.ts"
        exe, e = compile_(source, "realm-phase-false", PERRY_FACTS_SABOTAGE="realm_core:Intl")
        observed = observe(exe, e)
        assert observed.returncode == 86, observed
        assert observed.stderr.startswith(b"PERRY_FALSE_PROOF realm-phase: a compiled global read"), observed
        assert observed.stdout == b"core 1\n", observed
        for arm, extra in [("realm-phase-correct", {}), ("realm-phase-off", {"PERRY_REALM_TWO_PHASE": "0"})]:
            exe, e = compile_(source, arm, **extra)
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == oracle(source), (arm, observed)
        save("realm-phase", status=86)

    @arms.add("slot-key")
    def slot_key():
        source = fixtures / "slot-key.ts"
        exe, e = compile_(source, "slot-key-false", PERRY_FACTS_SABOTAGE="fixed_layout:Box")
        value = report(observe(exe, e))
        assert value["predicate"] == "F3 slot", value
        exe, e = compile_(source, "slot-key-correct")
        observed = observe(exe, e)
        assert observed.returncode == 0 and observed.stdout == oracle(source), observed
        save("slot-key", status=86, key=value["key"])

    # A class with reservations (#14485): a reserved key's witness admits
    # the hole at its slot behind the read's hole compare, and a key added
    # out of the layout's order through its overflow entry
    # (WPF_MAYBE_ABSENT, `slot_ref`). With the facts' constructor order
    # check off (`PERRY_FACTS_CTOR_ORDER=0`) `d` is claimed definite, but
    # its constructor store is the family-admitted store-or-put
    # (`perry_family_run_admits`, `perry_store_or_put`), which installs the
    # key through the overflow: the claim makes no wrong store, in check
    # mode or in a normal build. Both arms run as Node runs the program and
    # the read's slot witness passes.
    @arms.add("slot-key-reserved")
    def slot_key_reserved():
        source = fixtures / "slot-key-reserved.ts"
        for arm, extra in [("slot-key-reserved-correct", {}), ("slot-key-reserved-order-off", {"PERRY_FACTS_CTOR_ORDER": "0"})]:
            exe, e = compile_(source, arm, **extra)
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == oracle(source), (arm, observed)
        save("slot-key-reserved", status=0)

    for name, wrong_claim in [("copy-store", "kind:Box.v=num"), ("copy-body", "activation:call+this+instance"), ("copy-inline", "activation:this")]:
        @arms.add(name, name, wrong_claim)
        def copy_arm(name, wrong_claim):
            source = fixtures / (name + ".ts")
            exe, e = compile_(source, name, PERRY_FACTS_SABOTAGE=wrong_claim)
            values = [report(observe(exe, e, branch)) for branch in ["first", "second"]]
            if name == "copy-inline":
                assert values[0]["copy"] != values[1]["copy"], values
            inventory = [json.loads(line) for line in Path(str(exe) + ".facts.jsonl").read_text().splitlines() if line]
            emitted = [copy for row in inventory for copy in row.get("emitted_checks", [])]
            assert all(value["copy"] in emitted for value in values), (values, emitted)
            assert values[0]["module"] == values[1]["module"] and values[0]["key"] == values[1]["key"], values
            exe, e = compile_(source, name + "-correct")
            for branch in ["first", "second"]:
                observed = observe(exe, e, branch)
                assert observed.returncode == 0 and observed.stdout == oracle(source, branch), observed
            save(name, copies=[value["copy"] for value in values])

    @arms.add("manifest")
    def manifest():
        exe, e = compile_(fixtures / "manifest.ts", "manifest")
        inventory = [json.loads(line) for line in Path(str(exe) + ".facts.jsonl").read_text().splitlines() if line]
        assert len({row["identity"] for row in inventory}) == len(inventory), inventory
        assert all(bool(row.get("check")) + bool(row.get("reason")) + bool(row.get("dead")) == 1 for row in inventory), inventory
        assert all(row.get("emitted_checks") for row in inventory if row.get("check")), inventory
        uncovered = sum(bool(row.get("reason")) for row in inventory)
        assert uncovered == 3, (uncovered, inventory)
        # `value.call(undefined)` is a Number call (P2): consumed and checked.
        assert sum(row.get("consumed", False) for row in inventory) == 3, inventory
        assert any(row.get("check") == "numeric result" and row.get("emitted_checks") for row in inventory), inventory
        save("manifest", consumed=len(inventory), uncovered=uncovered)

    # VFZERO1: a tolerated -0 that no use observes passes the absorb
    # witnesses, and every absorb claim is checked (the accounting).
    @arms.add("zero-sign-tolerated")
    def zero_sign_tolerated():
        source = fixtures / "zero-sign-tolerated.ts"
        exe, e = compile_(source, "zero-sign-tolerated", PERRY_VERIFY_ZERO_SIGN_REPORT="1")
        observed = observe(exe, e)
        assert observed.returncode == 0 and observed.stdout == oracle(source), observed
        compiled = (args.out / "zero-sign-tolerated.compile").read_text()
        totals = re.search(r"zero-sign absorbs: claims (\d+) checked (\d+) unchecked (\d+)", compiled)
        assert totals and int(totals.group(1)) >= 3 and int(totals.group(3)) == 0, compiled
        rows = [json.loads(l) for l in Path(str(exe) + ".zero-sign.jsonl").read_text().splitlines()]
        assert rows and all(r["checked"] for r in rows), rows
        save("zero-sign-tolerated", status=0, claims=int(totals.group(1)))

    @arms.add("passing-path")
    def passing_path():
        samples = []
        for mode in ["0", "1"]:
            exe, e = compile_(fixtures / "passing.ts", "passing-" + mode, PERRY_VERIFY_FACTS=mode, PERRY_GC_LOG="1")
            observed = observe(exe, e)
            assert observed.returncode == 0 and observed.stdout == oracle(fixtures / "passing.ts"), observed
            measured = observe(exe, e, "measure")
            assert measured.returncode == 0, measured
            collections = len(re.findall(rb"^\[gc-log\]", measured.stderr, re.M))
            allocated = int(re.search(rb"^allocated (\d+)$", measured.stdout, re.M).group(1))
            assert collections > 0, measured.stderr
            samples.append(dict(collections=collections, allocated=allocated))
            if mode == "1":
                checks = re.search(rb"(\d+) checks, 0 violations", measured.stderr)
                assert checks and int(checks.group(1)) >= 1000, measured.stderr
        assert samples[0] == samples[1], samples
        save("passing-path", **samples[1])
    # A check build enters the indexed-owner region it emits: the admission
    # block branches to the region's own loop, not to the original one.
    @arms.add("owner-region-entered")
    def owner_region_entered():
        ll = args.out / "owner-region-entered.ll"
        ll.mkdir(exist_ok=True)
        compile_(fixtures / "owner-brand-negative.ts", "owner-region-entered", PERRY_SAVE_LL=str(ll))
        text = "".join(f.read_text() for f in ll.glob("*.ll"))
        assert "\nindexed.owner.slow" in text and "br label %indexed.owner.fast" in text
        save("owner-region-entered", status=0)

    # A fixture that no arm compiles is an arm somebody lost.
    @arms.add("every-fixture-has-an-arm")
    def every_fixture_has_an_arm():
        unused = sorted(f.relative_to(fixtures).as_posix() for f in fixtures.rglob("*.ts") if f not in compiled_sources)
        assert not unused, f"fixtures without an arm: {unused}"

    arms.run()
    return arms.finish()


if __name__ == "__main__":
    raise SystemExit(main())
