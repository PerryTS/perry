#!/usr/bin/env python3
"""Static GC root-dominance checker for perry-emitted LLVM IR.

Invariant checked
-----------------
For any GC-managed value materialized in a function, the shadow-slot root
store that makes it visible to the precise-root collector must DOMINATE (in
the CFG sense: be on every path before) any subsequent site that can trigger
a collection.

A violation is a triple (alloc A, activating bind B, collecting call C) where
there exists a CFG path  A -> ... -> C -> ... -> B, i.e. the value is live in
an SSA register / an unrooted alloca while a collection can run.

Why this exists (#7154)
-----------------------
Two bugs of this exact class have shipped. #7184: the root store was emitted
but its slot index fell outside the pushed shadow frame, so
`js_shadow_slot_bind` bounds-checked it and silently no-opped. #7186: the root
store was emitted in-frame but *after* a call that allocates, so a back-edge
poll inside that call ran an evacuating minor while the value was live only in
an SSA register. Both present identically — a rooted slot holding a dangling
pointer, surfacing cycles later as "TypeError: value is not a function" — and
neither is visible to any runtime GC probe, because at the moment of the
collection there is nothing for the collector to find.

This checker is the instrument that finds them statically, over a whole corpus,
before they reach a crash.

Usage
-----
    # dump the IR (writes .perry-trace/llvm/*.ll)
    PERRY_GC_MOVING_LOOP_POLLS=1 \
        perry compile app.ts --target wasi --no-link -o /tmp/app --trace llvm

    python3 scripts/gc/gc_root_dominance_check.py .perry-trace/llvm [-v]
    python3 scripts/gc/gc_root_dominance_check.py .perry-trace/llvm --any-def
    python3 scripts/gc/gc_root_dominance_check.py .perry-trace/llvm --moving-only

The WASI platform emits every root store in the `@js_shadow_slot_bind`
call form; native targets have no root records (the collector scans the stack).
`PERRY_GC_MOVING_LOOP_POLLS=1` is what puts `js_gc_loop_safepoint` in the IR,
which is what the `MOVING` classification keys on.

Modes
-----
`--any-def` (default off) anchors on ANY call whose result reaches the root
store, not just the known allocation intrinsics — broader, noisier.
`--moving-only` keeps only violations whose window contains a call that can
transitively reach a moving-minor safepoint.

Soundness
---------
One-sided by design. `NONCOLLECTING` is the only place a call is declared safe,
and every entry names the runtime source line that proves it; anything
unrecognised counts as a collection point. A missing entry costs a false
positive, never a missed bug. Dominance is real CFG dominance (Cooper/Harvey/
Kennedy) and the window is path-based, so a loop back edge is not mistaken for
an intra-iteration path — a naive line-order scan produced 8 false positives
where this reports none.

Exit code is 1 when any violation is reported, so it can gate.

Gating
------
A dominance gate that cannot fail is worse than none, so three things are
enforced rather than assumed (CLAUDE.md, "four ways a gate can be unable to
fail"):

* **empty input is an error, not a pass.** No paths, a path that holds no
  `.ll`, or a typo'd flag exits 2 with a message instead of printing
  `violations: 0`.
* **the subject must be live.** `--min-files` / `--min-binds` assert that the
  corpus actually contained modules and actually contained root stores. A green
  verdict over zero binds proves nothing and is refused.
* **malformed IR is an error, not a silent skip.** A function body whose first
  line is not a label used to parse to zero blocks and be dropped without a
  word — a planted violation vanished and the run exited 0. Both that and a
  label-shaped line the parser cannot read now raise.

`--self-test` compiles two in-file fixtures — one with a planted violation of
exactly this class, one identical but with the root store hoisted above the
collection point — and asserts the checker reports the first and clears the
second. It is the "assert the gate can fail" arm, and CI runs it next to the
real corpus.
"""
import argparse
from pathlib import Path
import contextlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections import defaultdict, deque

# ---------------------------------------------------------------- IR parsing

# LLVM QUOTES an identifier it cannot print bare, and `$` is one of the
# characters that forces it — so every representation-selection specialisation
# perry emits (`…$typed_f64`, `…$generic`, `…$spec_i32`) is printed
# `@"name$suffix"`. `[\w.$]+` cannot match across the quotes, DEFINE_RE
# therefore did not match the line, `cur` stayed None, and **the entire
# function body was skipped without a word** — the exact silent-skip this
# parser raises MalformedIR elsewhere to prevent.
#
# Measured: 175 of 2452 defines (7.1%) in the native corpus, and ZERO in the
# shadow corpus — perry's own writer prints those names bare, LLVM's printer
# quotes them, so this bites the native lowering only and the existing shadow
# arms were never affected. Not a random 7% either: repsel specialisations are
# exactly where `docs/src/internals/gc-rooting-invariant.md` says a
# representation change moves the rooting obligation. Found because a seeded
# violation went unreported in a function that was not being parsed at all.
DEFINE_RE = re.compile(r'^define\s+.*?@(?:"([^"]*)"|([-\w.$]+))\s*\(')
# A `define` this parser cannot name must be LOUD. Silently skipping it reports
# every function in it clean.
DEFINE_SHAPED_RE = re.compile(r"^define\b")
# A trailing `; preds = %a, %b` comment is LLVM's own printed form (`llvm-dis`,
# `opt -S`, `clang -S -emit-llvm`). Perry's writer never emits it, but pointing
# this tool at LLVM-canonical IR is the obvious thing to try, and rejecting the
# label there used to append it to the PREVIOUS block — collapsing the whole
# function into one and producing exactly the line-order false positives the
# docstring above says real dominance avoids.
#
# `-` is in the bare identifier class because LLVM's own identifiers allow it
# and LLVM's own passes USE it. LLVM quotes labels that contain other bytes,
# including the `$`-bearing names produced when a repsel-specialised function
# is inlined. A declaration prints as `"name$part":` and its references as
# `%"name$part"`; both must normalize to the same CFG key. Keep escape spelling
# intact rather than decoding it: LLVM prints the same spelling at declaration
# and use sites, and equality is the only operation this parser needs.
LLVM_LABEL_TOKEN = r'(?:"(?:[^"\\]|\\.)*"|[-\w.$]+)'
LABEL_RE = re.compile(rf"^({LLVM_LABEL_TOKEN}):\s*(?:;.*)?$")
# Anything that ends in `:` and is not an instruction is label-SHAPED. If the
# strict form above declines it, that is a parser gap and must be loud.
LABEL_SHAPED_RE = re.compile(r"^[^\s=]+:\s*(?:;.*)?$")
ASSIGN_RE = re.compile(r"^\s*%([\w.$]+)\s*=\s*(.*)$")
# LLVM prints one INSTRUCTION per record, not one per line: an `invoke` puts
# `to label %ok unwind label %lpad` on a continuation line, and a `landingpad`
# puts its `cleanup` / `catch` / `filter` clauses on theirs. Perry's own writer
# never wraps, so the shadow corpus has none of these — but the native corpus
# has 349 of each, and every one of them is an invoke whose CFG EDGES live on
# the wrapped line. Read line-at-a-time, `build_cfg` finds no successor for the
# invoke's block, every block below it becomes unreachable, `dominators` gives
# them no idom, and `dominates()` then answers False for every pair — a
# silently empty verdict over a corpus that parsed. So continuation lines are
# folded onto the instruction they belong to, and the set of heads is closed
# and asserted (`_CONTINUATION_HEAD_RE`) rather than "anything indented".
_CONTINUATION_HEAD_RE = re.compile(
    r"^\s+(?:to label %|unwind label %|cleanup\b|catch\b|filter\b)")
# `invoke` (#7302) is a call with an unwind edge — it must be seen as a call
# here or every collecting call inside a `try` body would be invisible to the
# dominance analysis (a silent false-green for exactly the functions where
# rooting is hardest).
CALL_RE = re.compile(r"\b(?:call|invoke)\s+[^@]*@([\w.$]+)\(")
BIND_RE = re.compile(r"call void @js_shadow_slot_bind\(i32 (\d+), ptr %([\w.$]+)\)")
CLEAR_RE = re.compile(r"call void @js_shadow_slot_set\(i32 (\d+), i64 0\)")
STORE_RE = re.compile(r"^\s*store\s+(?:volatile\s+)?([\w\[\]x* ]+?)\s+([^,]+),\s*ptr %([\w.$]+)")
# All CFG-edge readers use the same token grammar as LABEL_RE. A narrower
# branch regex drops the edge rather than failing, which makes reachable blocks
# look dead and can turn a real dominance violation into a clean result.
BR_UNCOND_RE = re.compile(rf"^\s*br label %({LLVM_LABEL_TOKEN})")
BR_COND_RE = re.compile(
    rf"^\s*br i1 [^,]+, label %({LLVM_LABEL_TOKEN}), "
    rf"label %({LLVM_LABEL_TOKEN})"
)
SWITCH_LABEL_RE = re.compile(rf"label %({LLVM_LABEL_TOKEN})")
# Invoke edges (#7302): normal destination + unwind destination. The invoke
# terminates its block; the continuation label follows immediately in the
# emitted text and both successors must appear in the CFG or the landing pad
# (and everything reached through it) would be dropped as unreachable.
INVOKE_EDGE_RE = re.compile(
    rf"\binvoke\b.*\bto label %({LLVM_LABEL_TOKEN}) unwind label "
    rf"%({LLVM_LABEL_TOKEN})"
)


def llvm_label_name(token):
    """Normalize a bare or quoted LLVM block token for CFG comparisons."""
    return token[1:-1] if token.startswith('"') else token


# ------------------------------------------------- statepoint IR vocabulary
#
# The native lowering (#7370, the default on every target whose frames the
# runtime can walk) expresses roots as `gc.statepoint` relocation bundles
# rather than `@js_shadow_slot_bind` calls. One printed statepoint:
#
#   %tok = call token (i64, i32, ptr, i32, i32, ...)
#          @llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0,
#              ptr elementtype(i64 (i64, i64)) @js_object_get_field_by_name_f64,
#              i32 2, i32 0, i64 %r21, i64 %r25, i32 0, i32 0)
#          [ "gc-live"(ptr addrspace(1) %rs4gc.s5, ptr addrspace(1) %rs4gc.s4) ]
#
# Two things have to be read out of it and NEITHER survives a substring scan:
#
#   the WRAPPED CALLEE, which is the operand after the balanced
#   `elementtype(...)` attribute. `) @` appears twice on the line — once
#   closing the intrinsic's own `(i64, i32, ptr, i32, i32, ...)` signature and
#   once closing `elementtype(…)` — and the first belongs to
#   `@llvm.experimental.gc.statepoint.p0`. Reading that as the callee makes
#   every safepoint in every function identical.
#
#   the LIVE SET, whose every operand is spelled `ptr addrspace(1) %r`. A scan
#   to the first `)` truncates the list at `"ptr addrspace(1"`, finds no `%`,
#   and reports an EMPTY live set for every statepoint in every program.
#
# Both mistakes were made and caught on the Rust side of this
# (`perry-codegen/src/native_root_coverage/mod.rs`, which parses the same
# construct for its unit tests); this is a port of that reader, not a second
# derivation of it, and `self_test` carries the same two arms.
STATEPOINT_MARK = "@llvm.experimental.gc.statepoint."
RELOCATE_MARK = "@llvm.experimental.gc.relocate."
GC_RESULT_MARK = "@llvm.experimental.gc.result."
RELOCATE_RE = re.compile(
    r"@llvm\.experimental\.gc\.relocate\.\w+\(token %([\w.$]+),")
GC_RESULT_RE = re.compile(
    r"@llvm\.experimental\.gc\.result\.\w+\(token %([\w.$]+)\)")


def _balanced_group(text, marker):
    """Contents of the parenthesised group opened by `marker`, honouring nesting.

    Returns `(inner, end_index)` where `end_index` is the offset just past the
    closing paren, or `None` when the marker is absent or unbalanced.
    """
    start = text.find(marker)
    if start < 0:
        return None
    open_at = start + len(marker)
    depth = 1
    for i in range(open_at, len(text)):
        ch = text[i]
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
            if depth == 0:
                return text[open_at:i], i + 1
    return None


def statepoint_callee(text):
    """The `@name` after the balanced `elementtype(...)`, or None if indirect."""
    got = _balanced_group(text, "elementtype(")
    if got is None:
        return None
    _inner, end = got
    after = text[end:].lstrip()
    if not after.startswith("@"):
        return None            # indirect callee: a `%reg` sits here instead
    name = re.match(r"[\w.$]+", after[1:])
    return name.group(0) if name else None


def statepoint_live_set(text):
    """SSA registers in the `"gc-live"` operand bundle, in printed order."""
    got = _balanced_group(text, '"gc-live"(')
    if got is None:
        return ()
    inner, _end = got
    live = []
    for operand in inner.split(","):
        operand = operand.strip()
        # `ptr addrspace(1) %r` -- the register is the last whitespace-separated
        # token. Constants (`null`, `undef`) legitimately appear and are not
        # registers; they are dropped by the `%` test rather than by position.
        parts = operand.rsplit(" ", 1)
        if len(parts) == 2 and parts[1].startswith("%"):
            live.append(parts[1][1:])
    return tuple(live)


def strip_trailing_comment(text):
    """Drop LLVM's trailing `; …` annotation, honouring string constants.

    Not cosmetic. `rewrite-statepoints-for-gc` annotates every relocation with
    the register it relocated:

        %s8.relocated = call ... @llvm.experimental.gc.relocate.p1(token %t,
            i32 0, i32 0)  ; (%.0, %.0)

    `uses()` matches whole SSA operands anywhere in the instruction text, so
    that comment reads as a use of `%.0` — and since a relocation always sits
    below the safepoint it belongs to, EVERY relocated value was reported stale
    at its own relocation. Measured before this: 186 of 326 hits on a 21-module
    corpus had `sink=llvm.experimental.gc.relocate.p1`, i.e. the majority of
    the mode's output was LLVM's own bookkeeping quoted back at it.
    """
    in_str = False
    for i, ch in enumerate(text):
        if ch == '"':
            in_str = not in_str
        elif ch == ";" and not in_str:
            return text[:i].rstrip()
    return text


class Insn:
    __slots__ = ("text", "block", "idx", "result", "callee", "is_statepoint",
                 "live", "token")

    def __init__(self, text, block, idx):
        text = strip_trailing_comment(text)
        self.text = text
        self.block = block
        self.idx = idx
        m = ASSIGN_RE.match(text)
        self.result = m.group(1) if m else None
        c = CALL_RE.search(text)
        self.callee = c.group(1) if c else None
        self.is_statepoint = False
        self.live = ()
        self.token = None
        if self.callee is not None and STATEPOINT_MARK[1:] in self.callee:
            # ★ `callee` becomes the WRAPPED callee, deliberately.
            #
            # Every consumer in this file — `is_collecting`,
            # `compute_poll_reaching`, the `--moving-only` classification, the
            # `RECEIVER_SINKS` ranking — asks "what function does this call?".
            # Under RS4GC the textual callee is always
            # `llvm.experimental.gc.statepoint.p0`, so leaving it alone would
            # make every safepoint in the corpus indistinguishable and
            # `--moving-only` would classify nothing. Rewriting it here means
            # those consumers keep working unmodified against both lowerings,
            # which is the entire argument for this being a mode rather than a
            # second script.
            self.is_statepoint = True
            self.live = statepoint_live_set(text)
            self.token = self.result
            wrapped = statepoint_callee(text)
            self.callee = wrapped if wrapped is not None else "<indirect>"


class Func:
    def __init__(self, name):
        self.name = name
        self.blocks = []               # ordered block labels
        self.insns = defaultdict(list)  # label -> [Insn]
        self.succs = defaultdict(set)
        self.preds = defaultdict(set)
        # Globals this function's module defines `constant`; see
        # `CONSTANT_GLOBAL_DEF_RE`. Filled by `parse_file`.
        self.constant_globals = frozenset()


class MalformedIR(Exception):
    """The parser cannot model this IR, so any verdict over it would be a lie.

    Raised rather than skipped: a function the parser drops reports zero
    violations, which is indistinguishable from a clean one.
    """


def parse_file(path):
    funcs = []
    constant_globals = set()
    cur = None
    curblk = None
    with open(path, "r", errors="replace") as fh:
        for lineno, raw in enumerate(fh, 1):
            line = raw.rstrip("\n")
            if cur is None:
                cg = CONSTANT_GLOBAL_DEF_RE.match(line)
                if cg:
                    constant_globals.add(cg.group(1) if cg.group(1) is not None
                                         else cg.group(2))
                    continue
            m = DEFINE_RE.match(line)
            if m:
                cur = Func(m.group(1) if m.group(1) is not None else m.group(2))
                funcs.append(cur)
                curblk = None
                continue
            if DEFINE_SHAPED_RE.match(line):
                raise MalformedIR(
                    f"{path}:{lineno}: `define` whose function name this parser "
                    f"cannot read: {line.strip()[:120]!r}. Skipping it reports "
                    "every function in it clean, which is how 175 repsel "
                    "specialisations left the native corpus without a word."
                )
            if cur is None:
                continue
            if line.startswith("}"):
                if not cur.blocks:
                    raise MalformedIR(
                        f"{path}:{lineno}: @{cur.name} has no basic-block label. "
                        "The parser has no way to build a CFG for it, and a "
                        "silent skip would report it clean."
                    )
                cur = None
                curblk = None
                continue
            lm = LABEL_RE.match(line)
            if lm:
                curblk = llvm_label_name(lm.group(1))
                if curblk not in cur.insns:
                    cur.blocks.append(curblk)
                    cur.insns[curblk] = []
                continue
            if not line.strip():
                continue
            # A wrapped instruction record (`to label %ok unwind label %lpad`,
            # a landingpad's `cleanup`) belongs to the instruction above it.
            # Folding rather than dropping is what keeps an `invoke`'s two CFG
            # edges visible; see `_CONTINUATION_HEAD_RE`.
            if _CONTINUATION_HEAD_RE.match(line):
                if curblk is None or not cur.insns[curblk]:
                    raise MalformedIR(
                        f"{path}:{lineno}: continuation line with no "
                        f"instruction to attach it to: {line.strip()!r}"
                    )
                prev = cur.insns[curblk][-1]
                cur.insns[curblk][-1] = Insn(
                    prev.text + " " + line.strip(), curblk, prev.idx)
                continue
            if LABEL_SHAPED_RE.match(line.strip()):
                raise MalformedIR(
                    f"{path}:{lineno}: label-shaped line the parser cannot read: "
                    f"{line.strip()!r}. Appending it to the previous block would "
                    "merge two blocks and fabricate an intra-block path."
                )
            if curblk is None:
                # An instruction before the first label is LLVM's implicit
                # entry block (`%0`). Perry's writer never emits one, but if it
                # ever does, or if this is run over `llvm-dis` output, dropping
                # the instructions would hide every violation in the entry
                # block — which is where allocations live.
                raise MalformedIR(
                    f"{path}:{lineno}: instruction before the first label in "
                    f"@{cur.name}: {line.strip()!r} (implicit entry block)."
                )
            cur.insns[curblk].append(Insn(line, curblk, len(cur.insns[curblk])))
    constant_globals = frozenset(constant_globals)
    for f in funcs:
        f.constant_globals = constant_globals
        build_cfg(f)
    return funcs


def build_cfg(f):
    for b in f.blocks:
        for ins in f.insns[b]:
            t = ins.text
            m = BR_COND_RE.match(t)
            if m:
                f.succs[b].add(llvm_label_name(m.group(1)))
                f.succs[b].add(llvm_label_name(m.group(2)))
                continue
            m = BR_UNCOND_RE.match(t)
            if m:
                f.succs[b].add(llvm_label_name(m.group(1)))
                continue
            if t.strip().startswith("switch"):
                for lbl in SWITCH_LABEL_RE.findall(t):
                    f.succs[b].add(llvm_label_name(lbl))
                continue
            m = INVOKE_EDGE_RE.search(t)
            if m:
                f.succs[b].add(llvm_label_name(m.group(1)))
                f.succs[b].add(llvm_label_name(m.group(2)))
    for b, ss in list(f.succs.items()):
        for s in ss:
            f.preds[s].add(b)


# ------------------------------------------------------- collection-site model

# Runtime helpers that provably cannot allocate, run user code, or poll.
NONCOLLECTING = {
    # shadow stack / roots
    "js_shadow_slot_bind", "js_shadow_slot_set", "js_shadow_frame_enter",
    "js_shadow_frame_push", "js_shadow_frame_pop", "js_shadow_state_addr",
    "js_gc_temp_root_push", "js_gc_temp_root_get", "js_gc_temp_root_set",
    "js_gc_temp_root_truncate",
    # layout / barrier bookkeeping (no allocation); must agree with
    # `perry-codegen/src/gc_call_effects.rs` (`GcCallEffect::CannotCollect`).
    "js_write_barrier_root_nanbox", "perry_transition_cache_base",
    "js_transition_ic_note_hit",
    # S2 GC-leaf IC hits (`expr/ic_fast_split.rs`); audit in gc_call_effects.rs.
    "js_object_get_field_ic_fast",
    "js_class_field_get_ic_fast",
    "js_class_field_set_ic_fast",
    "js_put_value_set_packed_fast",
    "js_transition_ic_spill_append",
    "js_write_barrier_slot",
    "js_gc_register_global_root",
    # pure value predicates / bit twiddling
    "js_is_truthy", "js_nanbox_get_pointer",
    # string/compare.rs::js_string_compare -> utf16_cmp_bytes: pointer magnitude
    # guards, immutable byte slices, bounded word scans and UTF-16 iterators.
    # No allocations, locks, writes, coercions, or calls into the collector.
    # The boxed js_string_compare_value does allocate and stays collecting.
    "js_string_compare",
    # inline-cache guards: pure reads
    "js_typed_feedback_closure_direct_call_guard", "js_closure_exact_func_guard",
    "js_object_own_method_cache_miss",
    "js_packed_arraylike_loop_revalidate_live",
    # ctor identity selection
    "js_ctor_return_override",
    "llvm.lifetime.start.p0", "llvm.lifetime.end.p0",
    # verified non-allocating bookkeeping stores/reads (perry-runtime)
    "js_closure_set_capture_bits",   # closure/alloc.rs:477 raw slot write + layout note
    "js_closure_set_box_capture_ptr", # declared box edge + same raw slot write
    "js_closure_get_capture_bits",   # closure/alloc.rs:463 raw slot read
    "js_closure_set_capture_ptr", "js_closure_get_capture_ptr",
    "js_box_set_bits",
    "js_capture_cell_assert",                        # box.rs: cell probe, aborts on a non-cell
    "js_box_get_bits",                               # box.rs: raw cell access
    "js_i32_box_set", "js_bool_box_set",
    "js_i32_box_get", "js_bool_box_get",            # registry check + raw read, no TDZ
    # Box release (#8208): registry remove + positive-cache evict + raw cell
    # clear + a push onto a TLS quarantine Vec. No GC-heap allocation, no user
    # code, no collection trigger — the same audit as the accessors above, and
    # required here for the one-way containment gc_call_effects.rs documents
    # (#7510: letting these two lists drift one-sided printed 358 spurious
    # violations once the corpus widened).
    "js_box_release", "js_i32_box_release", "js_bool_box_release",
    # #10464 scope-exit release (box/scope_release.rs): the same publish, or a
    # TLS pending-map insert for a closure-captured cell.
    "js_box_scope_release", "js_i32_box_scope_release",
    "js_bool_box_scope_release",
    "js_write_barrier",                              # gc/barrier.rs:930
    "js_tdz_suppress_begin", "js_tdz_suppress_end",  # box.rs:242/248 counter
    "js_array_note_numeric_write",                   # array/header.rs:1443
    "js_array_note_numeric_write_value",             # the note + a header read + a leaf conversion
    # #11522: the `.length` fast lane only. `js_array_length` itself is NOT
    # here: its Proxy arm runs the `get` trap and its object arm runs getters
    # and `valueOf`, so it can collect.
    "js_array_length_leaf",                          # array/indexing.rs
    # R-HEAL-HOLDER's resolver: `clean_owned_arr_ptr`, a validated header
    # walk of the forwarding chain (plus its compression store); no lazy
    # materialization, no allocation (array/forwarding.rs).
    "js_array_forwarded_head",
    # #9480 dispatch probes. `js_object_get_class_id` is address checks,
    # Set/Map registry membership reads, validated GcHeader reads, and one
    # scalar load (object/field_get_set/field_ops.rs). The own-field helper
    # validates an Object + live dense keys array, compares raw string slots,
    # then reads the matching inline/overflow field
    # (object/object_ops/accessors.rs). Its scan deliberately bypasses generic
    # array accessors, whose lazy/exotic/accessor paths are not leaf-safe.
    # Neither call graph allocates in the Perry heap, polls, throws, or enters
    # generated JS. Rust/TLS table initialization cannot arm Perry GC; both
    # exports are non-unwinding `extern "C"` with no explicit panic path.
    "js_object_get_class_id", "js_object_get_own_field_or_undef",
    "js_object_mark_class", "js_class_object_pin_parent",
    "js_new_target_get", "js_new_target_set",
    # object/this_binding.rs -- the compiled `new` bridge: swaps the cell and
    # pushes/pops the displaced value on a Rust Vec (the bridge stack, a
    # scanned root). No Perry allocation, no user code, no poll.
    "js_new_target_enter", "js_new_target_leave",
    # closure/unbox.rs:25 -- a tag check on the NaN-boxed callee and a low-48
    # mask. No allocation, no user code, no poll. It sits between every
    # dynamic call's last argument and its `js_closure_callN`, so leaving it
    # out reported the whole argument list of every 1-arg dynamic call as
    # stale (372 of the 729 fatal sinks) with `MOVING: no`.
    #
    # `js_closure_unbox_callee_checked_rebind` is deliberately NOT here: it
    # calls `clone_closure_rebind_this`, which allocates a replacement closure
    # (closure/dynamic_props.rs:1040) when the callee captures `this`. That one
    # IS a collection point, and #7154's fix re-reads the arguments below it.
    "js_closure_unbox_callee_checked",
    # `js_gc_note_slot_layout` (gc/layout.rs:814) and its `_aware` sibling
    # (:833). `_aware` is the same body behind an early return taken when
    # neither the new nor the old bits are pointer-bearing, so it does strictly
    # LESS than the entry point beside it -- the same "differ only by doing
    # less" argument this file already accepts for `declare` vs `init` above.
    # A phantom third spelling, `js_gc_layout_note_slot`, sat in this set (and
    # in `root_reload.rs`) and matched no symbol in the tree.
    "js_gc_note_slot_layout", "js_gc_note_slot_layout_aware",
    "js_string_addref_if_heap_string",
    # `js_get_string_pointer_unified` is deliberately NOT here. Its SSO branch
    # calls `js_string_materialize_to_heap`, which allocates (value/nanbox.rs:268),
    # so it is a collection point by this file's one-sided rule even though the
    # collection it can cause is currently always non-moving. See #7213.
}

# The single site where an evacuating (moving) minor runs.
MOVING_POLL = "js_gc_loop_safepoint"

# Result-producing calls that materialize a fresh GC object.
#
# ------------------------------------------------------------------ THE AUDIT
# This list is enumerated from the runtime's actual exported entry points, NOT
# guessed from a naming convention, because guessing a convention is precisely
# how it has failed twice:
#
#   * `js_implicit_this_set` (#7226) -- a root READ that was not modelled, so
#     `prev_this` survived two PRs that were looking straight at it;
#   * `js_regexp_new` (#7154, this change) -- the regex carried an alternative
#     spelled `regexp_alloc\w*`, and **no such symbol has ever existed**. The
#     `/re/.test(s)` lowering holds `js_regexp_new`'s raw result in a register
#     across `js_jsvalue_to_string_coerce`, and the checker reported nothing
#     because the register had no recognised heap-value source.
#
# The second one is the instructive one. `regexp_alloc\w*` was not a typo, it
# was an ASSUMED convention: whoever wrote it knew a RegExp allocates and
# extrapolated the `_alloc` suffix from its neighbours. Reconciling every
# alternative below against the real symbol table (`grep -rhoE 'extern "C" fn
# js_\w+'` over perry-runtime + perry-stdlib, intersected with the names
# perry-codegen actually declares) found FOUR alternatives in the same state --
# `regexp_alloc\w*`, `promise_alloc\w*`, `bigint_alloc\w*` and
# `typed_array_alloc\w*` matched nothing whatsoever. A quarter of the pattern
# was decorative.
#
# The root cause is that the runtime materializes fresh GC objects under THREE
# naming conventions and the old pattern modelled one:
#
#   `_alloc*`   js_object_alloc, js_array_alloc, js_closure_alloc, js_box_alloc,
#               js_map_alloc, js_set_alloc, js_buffer_alloc, js_uint8array_alloc,
#               js_arguments_object_alloc, js_inline_arena_slow_alloc, ...
#   `_new*`     js_regexp_new, js_promise_new, js_symbol_new, js_date_new,
#               js_error_new, js_typed_array_new, js_weakmap_new, js_weakset_new,
#               js_url_new, js_boxed_string_new, js_array_buffer_new, ~140 more
#   `_create*`  js_object_create, js_array_create, js_vm_create_context,
#               js_crypto_create_hash, js_readline_create_interface, ~40 more
#
# So the three conventions are matched as conventions, and the constructors
# that use none of them are enumerated explicitly below. Widening is SAFE in
# the checker's one-sided direction: a name that is in fact not an allocation
# costs a false positive to triage, while a missing one costs a shipped
# use-after-free plus the investigation round it takes to find it by hand.
# When in doubt, add it.
JS_ALLOC_RE = re.compile(
    r"^js_("
    # -- convention 1: `*_alloc*`, including the arena's own slow path.
    r"\w*_alloc\w*|"
    # -- convention 2: `*_new*`. `js_regexp_new` is the #7154 residual.
    r"\w*_new\w*|"
    # -- convention 3: `*_create*`.
    r"\w*_create\w*|create_\w+|"
    # -- constructors using none of the three conventions -------------------
    # `new X(...)` / `X(...)` forms folded at HIR into a direct ctor call.
    r"\w*_construct|\w*_construct_call|\w*_construct_apply|"
    r"reflect_construct|new_function_construct\w*|super_construct_apply|"
    # fresh strings. Every one of these returns a *mut StringHeader the
    # caller holds raw; `string_coerce` and `jsvalue_to_string_coerce` are
    # the two the `/re/` lowerings feed.
    # `url_coerce_string` is the third `coerce -> *mut StringHeader` helper
    # (`crates/perry-runtime/src/url/mod.rs:116`); the other two are already
    # covered by `string_coerce` and `jsvalue_to_string\w*` above. It does not
    # match either, because after `js_` it reads `url_coerce_string`. That gap
    # is why the checker did not flag #7453, where `new URL(input, base)` held
    # its coerced pointer across the lowering of `base`. Verified to exist
    # before being added, per the extrapolated-suffix warning below.
    r"url_coerce_string|"
    # Its optional-base twin (null for `undefined`, else the same coercion).
    r"url_coerce_base|"
    # #10762's `_box` twins of the two coercions: the `String(x)` / `${x}`
    # lowerings now call these instead of `js_string_coerce` /
    # `js_template_string_coerce`, and return the NaN-boxed result -- a heap
    # string whenever the text does not fit an SSO immediate. Named exactly,
    # not `string_coerce\w*`, so `js_string_coerce_method_this` is not swept
    # in as an unmeasured coverage change.
    r"string_coerce_box|template_string_coerce_box|"
    r"string_concat\w*|string_coerce|string_from\w*|string_append|"
    r"jsvalue_to_string\w*|value_to_string\w*|number_to_string\w*|"
    r"string_repeat|string_slice|string_substring|string_substr|"
    r"string_pad_\w+|string_trim\w*|string_to_\w+_case|string_replace\w*|"
    r"string_split|string_normalize|string_at|string_char_at|"
    r"string_index_get_boxed|boxed_string\w*|"
    # fresh arrays: the copy-on-read Array.prototype methods, the ES2023
    # change-by-copy family, and the iterable/array-like converters.
    r"array_from\w*|array_clone\w*|array_concat\w*|array_slice|array_splice|"
    r"array_to_spliced|array_to_sorted\w*|array_to_reversed|array_with|"
    r"array_flat\w*|array_map|array_filter|array_like_to_array|"
    r"iterator_to_array|"
    # fresh objects/collections handed back as a whole
    r"object_keys\w*|object_values\w*|object_entries\w*|object_from_entries|"
    r"object_assign\w*|object_group_by|object_coerce|"
    # A rooted finalizer returns the refreshed heap receiver. Its result is
    # a new SSA snapshot and must not cross later collectors without a root.
    r"object_finalize_constfn_static|"
    r"object_get_own_property_descriptor\w*|object_get_own_property_names|"
    r"object_get_own_property_symbols|"
    r"map_from_iterable|set_from_iterable|map_group_by|"
    r"set_union|set_intersection|set_difference|set_symmetric_difference|"
    r"structured_clone\w*|"
    # module namespace objects, class-shape side tables, generator plumbing
    r"build_class_keys_array|create_namespace|create_native_module_namespace|"
    r"generator_attach_prototype|proxy_revocable|"
    # BigInt: no `_alloc` and no `_new`; the constructors are `_from_*`.
    #
    # NOT COVERED, AND DELIBERATELY LEFT UNCOVERED HERE: BigInt *arithmetic*
    # (`js_bigint_add`, `js_bigint_and`, `js_bigint_mul`, ...) allocates a fresh
    # BigInt and matches none of the three conventions. An alternative spelled
    # `bigint_\w+_op` used to sit here and matched nothing -- the same
    # extrapolated-suffix mistake as `regexp_alloc\w*`, in the same list, added
    # by the change that removed the first four. It is deleted rather than
    # widened because widening it is a coverage decision with its own false
    # positives (`js_bigint_equals` returns a bool), and that belongs in a
    # change that can measure the new hits. Tracked in the PR thread.
    r"bigint_from\w*|"
    # Buffers / typed arrays that spell it neither way. `array_buffer_slice`
    # and `typed_array_from\w*` were removed for the same reason: no such
    # symbols. The real one, `js_buffer_from_arraybuffer_slice`, is already
    # matched by `buffer_from\w*`.
    r"buffer_from\w*"
    r")$"
)

# Inline LLVM helpers are allocations too, in both the gc-leaf fast arm and
# the collecting slow arm. Keep fully qualified alternatives so the audit
# covers both ABIs rather than silently assuming everything starts with js_.
ALLOC_RE = re.compile(
    "^(" + "|".join("js_" + a for a in
                     JS_ALLOC_RE.pattern[len("^js_("):-len(")$")].split("|"))
    + r"|perry_birth_class|perry_birth_empty_array|perry_birth_empty_array_16"
    + r"|perry_birth_empty_array_n)$"
)


def codegen_birth_bodies():
    """Published inline LLVM helpers, read from their Rust definitions.

    Constants alone are not definitions: require the publish call and its raw
    LLVM body. This lets the allocation/poll audits reject renamed or removed
    helpers just as they reject missing runtime exports.
    """
    bodies = {}
    for _path, src in _rs_sources(("crates/perry-codegen/src/expr/inline_birth",)):
        names = dict(re.findall(r'const (\w+): &str = "(perry_birth_\w+)";', src))
        for m in re.finditer(r'publish\(\s*ctx,\s*(\w+),.*?r#"(.*?)"#', src, re.S):
            if m.group(1) in names:
                bodies[names[m.group(1)]] = m.group(2)
        bodies.update(_bodies_published_by_parameter(src, names))
    return bodies


def _bodies_published_by_parameter(src, names):
    """Helpers whose builder takes the name to publish as a parameter.

    `fn build(ctx, helper: &str, ..)` with `publish(ctx, helper, ..)` defines
    every constant its callers pass. The body is the raw LLVM text of the
    builder and of the argument-free functions it takes text from.
    """
    fns = {
        m.group(1): (m.group(2), m.group(3))
        for m in re.finditer(
            r"^(?:pub(?:\([^)]*\))? )?fn (\w+)\((.*?)\)[^{;]*\{\n(.*?)^\}",
            src, re.S | re.M)
    }

    def raw(text):
        return "\n".join(re.findall(r'r#"(.*?)"#', text, re.S))

    bodies = {}
    for builder, (params, body) in fns.items():
        published = re.search(r"\bpublish\(\s*ctx,\s*(\w+),", body)
        if not published or f"{published.group(1)}: &str" not in params:
            continue
        text = raw(body) + "".join(
            raw(fns[callee][1])
            for callee in re.findall(r"\b(\w+)\(\)", body) if callee in fns)
        if not text:
            continue
        for const in re.findall(rf"\b{builder}\(\s*ctx,\s*(\w+),", src):
            if const in names:
                bodies[names[const]] = text
    return bodies


# --------------------------------------------------------------------- AUDIT
#
# A regex alternative that matches nothing is the gate-can't-fail pattern in
# regex form: it reads as coverage, it costs nothing to keep, and it is
# indistinguishable from real coverage until a bug slips through the hole it
# was supposed to close. This has now happened twice in this one pattern:
#
#   * `regexp_alloc\w*`, `promise_alloc\w*`, `bigint_alloc\w*`,
#     `typed_array_alloc\w*` -- four dead alternatives, found only because
#     `js_regexp_new` cost #7154 a full investigation round;
#   * `array_of`, `array_group_by`, `bigint_\w+_op`, `typed_array_from\w*`,
#     `array_buffer_slice` -- five MORE, introduced by the change that removed
#     the first four, and found by running this auditor against it.
#
# The second round is the argument for automating it. A prose audit does not
# survive its own next edit; the enumeration below is checked by CI instead
# (`--audit-alloc-re`), so an alternative cannot go dead without going red.
#
# Deleting a dead alternative changes NOTHING about what the checker matches --
# that is what "matches no symbol" means -- so this is not a narrowing.

# `"C-unwind"` counts too. It is a distinct ABI string but the SAME exported
# C symbol, and the runtime uses it for every entry point a JS exception may
# unwind through -- `js_throw`, the whole `js_native_call_method*` dispatch
# family, `js_closure_call2`. Matching only `"C"` made those 18 symbols
# invisible to every consumer of `runtime_symbols`: `--audit-poll-capable`
# reported `js_closure_call2` as naming nothing (it names a real, exported
# symbol), and the alloc/poll classifications silently under-counted the
# calls most likely to allocate. The name was never wrong; the scanner was.
_EXTERN_C_FN_RE = re.compile(r'extern\s+"C(?:-unwind)?"\s+fn\s+(js_\w+)')

# 2026-09-22: the SAME under-count again, one layer further in. The regex above
# needs the LITERAL name after `fn`, so every symbol defined THROUGH A MACRO is
# invisible to it -- the macro body reads `pub extern "C" fn $name`. 56 exported
# `js_*` symbols were missing, and two of them were in POLL_CAPABLE_RUNTIME, so
# `--audit-poll-capable` reported them as naming nothing. They are
# `String.prototype.replace(re, fn)`, which runs a USER JS CALLBACK -- deleting
# the entries, which is what the report invited, would have dropped coverage of
# a real poll point and turned the audit green.
#
# The discriminator that works is ITEM POSITION: a macro that defines an export
# is invoked at column 0, while `assert_eq!(js_thread, ..)` inside a function
# body is indented and defines nothing. Validated against `nm` on a built
# archive: with this, every `_js_*` nm reports is covered, and the only names it
# adds beyond nm are the 17 `js_wasm_export_call_*` shims, which are real and
# simply absent from a non-wasm build. `--verify-symbols <archive>` re-runs that
# comparison on demand, because a widened regex is still a regex and the next
# macro family should fail loudly rather than silently.
_MACRO_ITEM_OPEN_RE = re.compile(r'^(?:\w+::)*\w+!\s*[({]')
_MACRO_ITEM_INLINE_RE = re.compile(
    r'^(?:\w+::)*\w+!\s*[({]\s*(js_\w+)\s*(?:=>|=(?!=)|[,)])')
# Export declarations can put a receiver-kind token before a literal fn.
# Read the declaration shape rather than listing the seven generated names.
_MACRO_ITEM_FN_RE = re.compile(
    r'(?m)^(?:\w+::)*\w+!\s*[({]\s*(?:\w+\s*,\s*)?fn\s+(js_\w+)\s*\(')
_MACRO_ITEM_ARG_RE = re.compile(r'^[ \t]+(js_\w+)\s*(?:=>|=(?!=)|[,)])')
# A checked/body declaration names two exports, with the shared operation
# after '='. Recognize its syntax, independent of the macro or method name.
_MACRO_ITEM_PAIR_RE = re.compile(
    r'^[ \t]*(js_\w+)\s*/\s*(js_\w+)\s*=')
# A row of an export list handed to a consumer macro: the symbol as an
# identifier, then the JavaScript name as a string.
_MACRO_ROW_RE = re.compile(r'(?m)^[ \t]+\((js_\w+),\s*"\w+",')

# The runtime crates that export the C-ABI surface perry-codegen calls.
SYMBOL_ROOTS = (
    "crates/perry-runtime/src", "crates/perry-stdlib/src",
    # The default stdlib archive bundles this provider after zlib's move out
    # of perry-stdlib. --verify-symbols found 47 otherwise invisible exports.
    "crates/perry-ext-zlib/src",
    # So does it these three (`perry-stdlib-static`'s dependencies).
    "crates/perry-ext-http/src", "crates/perry-ext-net/src",
    "crates/perry-ext-ws/src",
)

# One export per member of a Node module, named from a table at build time: no
# source spells the names, so they are known by their form. The templates are
# the builder's; if one changes there, its family is unseen again.
_NATIVE_EXPORT_SOURCE = "crates/perry-dispatch/src/native_callable_exports.rs"
_NATIVE_EXPORT_FAMILIES = ("js_native_export", "js_native_value")


def table_generated_symbols(names, source=_NATIVE_EXPORT_SOURCE):
    """The members of `names` that the native export table generates."""
    try:
        with open(source, encoding="utf-8") as fh:
            code = fh.read()
    except OSError:
        return set()
    families = [f for f in _NATIVE_EXPORT_FAMILIES if f'"{f}_{{}}_{{}}"' in code]
    if not families:
        return set()
    form = re.compile(rf"(?:{'|'.join(families)})_(?:[0-9a-f]{{2}})+_(?:[0-9a-f]{{2}})+\Z")
    return {name for name in names if form.match(name)}


def _macro_declaration_code(text):
    """Mask ordinary strings/comments without shifting declaration positions."""
    mask = lambda match: re.sub(r"[^\n]", " ", match.group(0))
    return _STRING_LIT_RE.sub(mask, _LINE_COMMENT_RE.sub(mask, text))


def _macro_defined_symbols(text):
    """`js_*` names passed to an ITEM-POSITION macro invocation in `text`.

    These shapes occur in the tree, and all of them define real exports:
      regex_value!(js_string_replace_regex_fn, false);
      wasm_export_call_shim!(js_wasm_export_call_0);
      two_operand_value_entry!(
          /// doc
          js_path_basename_ext_value => super::js_path_basename_ext, ..);
      concat_parts_fixed_entry! {
          js_string_concat_parts_2 = 2,
      }
    """
    out, lines, i = set(_MACRO_ITEM_FN_RE.findall(_macro_declaration_code(text))), _macro_declaration_code(text).split("\n"), 0
    while i < len(lines):
        if not _MACRO_ITEM_OPEN_RE.match(lines[i]):
            i += 1
            continue
        inline = _MACRO_ITEM_INLINE_RE.match(lines[i])
        if inline:
            out.add(inline.group(1))
        depth = 0
        for j in range(i, len(lines)):
            stripped = re.sub(r'//.*', '', lines[j])
            depth += (stripped.count('(') + stripped.count('{')
                      - stripped.count(')') - stripped.count('}'))
            pair_line = stripped[_MACRO_ITEM_OPEN_RE.match(stripped).end():] if j == i else stripped
            pair = _MACRO_ITEM_PAIR_RE.match(pair_line)
            if pair:
                out.update(pair.groups())
            if j > i:
                arg = _MACRO_ITEM_ARG_RE.match(lines[j])
                if arg:
                    out.add(arg.group(1))
            if depth <= 0:
                i = j + 1
                break
        else:
            i += 1
    if "macro_rules!" in text:
        out.update(_MACRO_ROW_RE.findall(text))
    return out


def _rs_sources(roots):
    for root in roots:
        if not os.path.isdir(root):
            continue
        for dirpath, _dirs, files in os.walk(root):
            for name in files:
                if name.endswith(".rs"):
                    path = os.path.join(dirpath, name)
                    with open(path, encoding="utf-8", errors="replace") as fh:
                        yield path, fh.read()


_C_EXPORT_DEF_RE = re.compile(
    r"(?m)^[ \t]*(?:[A-Za-z_]\w*[ \t*]+)+(js_\w+)\s*\([^;{}]*\)\s*\{"
)


def _c_symbol_bodies(roots):
    """Native C definitions and bodies, never prototypes or prose.

    Keep C exports in the same symbol and direct-call populations as Rust.
    Missing unsupported declaration shapes still fail archive verification.
    """
    for root in roots:
        if not os.path.isdir(root):
            continue
        for dirpath, _dirs, files in os.walk(root):
            for name in files:
                if not name.endswith('.c'):
                    continue
                with open(os.path.join(dirpath, name), encoding='utf-8', errors='replace') as fh:
                    src = _strip_noncode(fh.read())
                for match in _C_EXPORT_DEF_RE.finditer(src):
                    body = _balanced_body(src, match.end() - 1)
                    if body is not None:
                        yield match.group(1), body


def _macro_function_bodies(text):
    """Literal function bodies supplied to item-position export macros."""
    code = _macro_declaration_code(text)
    for match in _MACRO_ITEM_FN_RE.finditer(code):
        body = _balanced_body(code, match.end())
        if body is not None:
            yield match.group(1), body


def _macro_rule_bodies(text):
    """Every `macro_rules!` body in `text`, stripped to code.

    Attributed wholesale rather than per-arm: the point is only to let the
    call-graph walk SEE the `js_*` calls a generated function makes. Over-
    attribution can add an edge the specific arm would not have, which makes
    `--audit-poll-reach` stricter, never blinder -- the safe direction.
    """
    out = []
    for m in re.finditer(r'macro_rules!\s+\w+\s*', text):
        body = _balanced_body(text, m.end())
        if body is not None:
            out.append(_strip_noncode(body))
    return out


def runtime_symbols(roots=SYMBOL_ROOTS):
    """Every `js_*` export: Rust, native C, or macro-generated."""
    syms = set()
    for _path, src in _rs_sources(roots):
        syms.update(_EXTERN_C_FN_RE.findall(src))
        syms.update(_macro_defined_symbols(src))
    syms.update(name for name, _body in _c_symbol_bodies(roots))
    if roots == SYMBOL_ROOTS:
        syms.update(codegen_birth_bodies())
    return syms


def macro_generated_symbols(roots=SYMBOL_ROOTS):
    """Just the macro-generated half, for reports that must name the blindness.

    These have no per-symbol body in the source -- the body lives once, in the
    macro definition -- so the call-graph walk cannot see what they call.
    """
    syms = set()
    for _path, src in _rs_sources(roots):
        syms.update(_macro_defined_symbols(src))
    written = set()
    for _path, src in _rs_sources(roots):
        written.update(_EXTERN_C_FN_RE.findall(src))
    return syms - written


def _nm_candidates():
    """Symbol readers to try, most bitcode-capable first (#11496).

    Plain `nm` is the LAST resort, not the first: the runtime archives are
    thin-LTO, i.e. LLVM bitcode, which GNU nm reads as zero symbols without the
    LLVM plugin and Apple `nm` reads as zero on rustc's LTO output. `llvm-nm`
    reads bitcode natively; rustup's `llvm-tools` copy is tried before any
    other because it is the one whose bitcode reader matches rustc's LLVM.
    `PERRY_NM` pins a reader outright.
    """
    pinned = os.environ.get("PERRY_NM")
    if pinned:
        return [pinned]
    cands = []
    try:
        sysroot = subprocess.run(["rustc", "--print", "sysroot"],
                                 capture_output=True, text=True).stdout.strip()
        host = subprocess.run(["rustc", "-vV"], capture_output=True,
                              text=True).stdout
        host = next((l.split(":", 1)[1].strip() for l in host.splitlines()
                     if l.startswith("host:")), "")
        if sysroot and host:
            cands.append(os.path.join(sysroot, "lib", "rustlib", host, "bin",
                                      "llvm-nm"))
    except OSError:
        pass
    prefix = os.environ.get("LLVM_SYS_231_PREFIX")
    if prefix:
        cands.append(os.path.join(prefix, "bin", "llvm-nm"))
    cands += ["llvm-nm-23", "/opt/homebrew/opt/llvm/bin/llvm-nm",
              "/usr/local/opt/llvm/bin/llvm-nm", "llvm-nm", "nm"]
    seen, out = set(), []
    for c in cands:
        path = c if os.sep in c else shutil.which(c)
        if path and os.path.isfile(path) and path not in seen:
            seen.add(path)
            out.append(path)
    return out


def parse_nm_posix(text):
    """Defined, external `js_*` names in `nm -g -P` output.

    POSIX format (`name type value size`) is the one layout GNU nm, llvm-nm
    and Apple nm all emit, and its type column separates definitions from
    `U` references without relying on `--defined-only` spellings that differ
    between them. Mach-O prefixes C symbols with `_`; ELF and COFF do not, so
    the bare `js_` form is what a Linux archive reports -- matching only
    `_js_` is what made every Linux run read zero symbols (#11496).
    """
    syms = set()
    for line in text.splitlines():
        parts = line.split()
        if len(parts) < 2 or parts[1] in ("U", "u", "w", "v"):
            continue
        name = parts[0]
        if name.startswith("_js_"):
            name = name[1:]
        if name.startswith("js_"):
            syms.add(name)
    return syms


def nm_exported_symbols(archives, readers=None):
    """`js_*` symbols defined in `archives`, and the reader that found them.

    Ground truth, and a LOWER bound only: an archive built for one target omits
    every symbol the other targets' cfgs define, so the invariant to assert is
    `nm <= scanner`, never equality.

    Readers are tried in `_nm_candidates` order. A reader must successfully
    report definitions from every requested archive: a large readable runtime
    must not hide an unreadable stdlib behind the combined non-vacuity floor.
    Incomplete readers fall through; the caller reports all attempts if none
    can read the complete archive set.
    """
    archives = tuple(archives)
    tried = []
    for reader in (readers if readers is not None else _nm_candidates()):
        syms = set()
        notes = []
        complete = bool(archives)
        for archive in archives:
            try:
                proc = subprocess.run([reader, "-g", "-P", archive],
                                      capture_output=True, text=True)
            except OSError as e:
                complete = False
                notes.append(f"{archive}: {e}")
                continue
            definitions = parse_nm_posix(proc.stdout)
            syms |= definitions
            if proc.returncode != 0 or not definitions:
                complete = False
                detail = (proc.stderr.strip().splitlines()[0]
                          if proc.stderr.strip() else
                          f"exit {proc.returncode}, {len(definitions)} js_* definitions")
                notes.append(f"{archive}: {detail}")
        tried.append((reader, len(syms), notes))
        if complete:
            return syms, reader, tried
    return set(), None, tried


def alloc_re_alternatives():
    """The top-level alternatives inside ALLOC_RE's fully qualified group.

    Asserts the pattern's shape rather than assuming it: if ALLOC_RE is ever
    rewritten into a form this cannot decompose, that must be a loud failure,
    not an audit that silently checks zero alternatives.
    """
    pat = ALLOC_RE.pattern
    if not (pat.startswith("^(") and pat.endswith(")$")):
        raise MalformedIR(
            "ALLOC_RE is no longer of the form ^(...)$; the alternative "
            "audit cannot decompose it. Update alloc_re_alternatives() rather "
            "than leaving the audit silently vacuous.")
    inner = pat[len("^("):-len(")$")]
    if "(" in inner:
        raise MalformedIR(
            "ALLOC_RE now contains a nested group; splitting on '|' would "
            "produce bogus alternatives. Update alloc_re_alternatives().")
    return [a for a in inner.split("|") if a]


def dead_alloc_alternatives(symbols):
    """ALLOC_RE alternatives matching none of `symbols`, in pattern order."""
    dead = []
    for alt in alloc_re_alternatives():
        probe = re.compile("^(?:%s)$" % alt)
        if not any(probe.match(s) for s in symbols):
            dead.append(alt)
    return dead


def audit_alloc_re(roots=SYMBOL_ROOTS):
    """Exit status for `--audit-alloc-re`. 0 clean, 2 on a dead alternative."""
    syms = runtime_symbols(roots)
    # Non-vacuity first: an empty symbol set would report every alternative
    # dead, and a tiny one would report a plausible-looking few. Either way the
    # verdict would be about the scan, not about the pattern.
    if len(syms) < 500:
        print(f"error: found only {len(syms)} `extern \"C\" fn js_*` symbols "
              f"under {', '.join(roots)}. The audit is measuring its own scan, "
              "not ALLOC_RE. Run it from the repository root.", file=sys.stderr)
        return 2
    dead = dead_alloc_alternatives(syms)
    print(f"=== ALLOC_RE: {len(alloc_re_alternatives())} alternatives vs "
          f"{len(syms)} exported js_* symbols")
    if dead:
        print("error: ALLOC_RE alternatives that match no runtime symbol:",
              file=sys.stderr)
        for a in dead:
            print(f"  {a}", file=sys.stderr)
        print("An alternative that matches nothing reads as coverage and is "
              "not. Either it is misspelled -- check the real name in the "
              "runtime -- or the symbol was renamed or removed and the "
              "alternative should go with it.", file=sys.stderr)
        return 2
    print("=== every alternative matches at least one exported symbol")
    return 0


def dead_poll_capable(symbols):
    """`POLL_CAPABLE_RUNTIME` entries that name no exported symbol, sorted.

    No exceptions, deliberately — `MOVING_POLL` itself is a real export
    (`gc/policy.rs:1766`), so carving one out would be an unearned hole in the
    very audit that exists because unearned holes are the recurring bug here.
    """
    return sorted(n for n in POLL_CAPABLE_RUNTIME if n not in symbols)


# Macros that take a `js_*` name as their first argument WITHOUT defining it:
# assertions and formatting inside function bodies. Everything else indented is
# the shape `--audit-macro-item-position` exists to reject.
#
# This is an ALLOWLIST, and that is deliberate: an unknown macro reads as
# DEFINING, so it is a hit and the audit fails. A new assert-like macro is then
# a loud false positive that somebody fixes by adding one name here, which is
# the direction this gate should fail in. Inverting it into a list of known
# DEFINING macros is the obvious tidy-up later and would be wrong -- the next
# export macro nobody listed would be skipped in silence, which is the exact
# bug this file already shipped twice.
_NON_DEFINING_MACROS = frozenset((
    "assert", "assert_eq", "assert_ne", "debug_assert", "debug_assert_eq",
    "debug_assert_ne", "matches", "println", "eprintln", "print", "eprint",
    "write", "writeln", "format", "panic", "vec", "dbg", "todo", "unimplemented",
    # `fn_info!(body, n)` names a body to build its private `static INFO`
    # (a JsFunctionInfo); it defines no export.
    "fn_info",
))
_INDENTED_MACRO_RE = re.compile(
    r'^[ \t]+(?:\w+::)*(\w+)!\s*[({]\s*(js_\w+)\s*(?:=>|[,)])')

_INDENTED_MACRO_FN_RE = re.compile(
    r'(?m)^[ \t]+(?:\w+::)*(\w+)!\s*[({]\s*'
    r'(?:\w+\s*,\s*)?fn\s+(js_\w+)\s*\(')

_INDENTED_MACRO_PAIR_RE = re.compile(
    r'(?m)^[ \t]+(?:\w+::)*(\w+)!\s*[({]\s*'
    r'(js_\w+)\s*/\s*(js_\w+)\s*=')


def indented_macro_exports(roots=SYMBOL_ROOTS):
    """`[(path, lineno, macro, symbol)]` for INDENTED macro calls naming a `js_*`.

    `runtime_symbols` recognises a macro-defined export by ITEM POSITION --
    column 0. That is a heuristic, and it is allowed to be one ONLY because a
    miss is caught: `--verify-symbols` turns it into a red build against `nm`.
    But that check needs built archives, so it lives in the label-gated
    workflow and speaks after the fact. This audit is the build-free half that
    can run in `lint`, a REQUIRED context, and it enforces the heuristic's
    precondition directly: if an export macro is ever wrapped in an inline
    `mod` (or otherwise indented), say so at PR time instead of silently
    dropping the symbol.
    """
    hits = []
    for path, src in _rs_sources(roots):
        for lineno, line in enumerate(src.split("\n"), 1):
            m = _INDENTED_MACRO_RE.match(line)
            if m and m.group(1) not in _NON_DEFINING_MACROS:
                hits.append((path, lineno, m.group(1), m.group(2)))
        for m in _INDENTED_MACRO_FN_RE.finditer(_macro_declaration_code(src)):
            if m.group(1) not in _NON_DEFINING_MACROS:
                hits.append((path, src.count("\n", 0, m.start()) + 1,
                             m.group(1), m.group(2)))
        for m in _INDENTED_MACRO_PAIR_RE.finditer(_macro_declaration_code(src)):
            if m.group(1) not in _NON_DEFINING_MACROS:
                for sym in m.group(2, 3):
                    hits.append((path, src.count("\n", 0, m.start()) + 1,
                                 m.group(1), sym))
    return sorted(hits)


def audit_macro_item_position(roots=SYMBOL_ROOTS):
    """Exit status for `--audit-macro-item-position`. 0 clean, 2 on a hit."""
    symbols = runtime_symbols(roots)
    if len(symbols) < 500:
        print(f"error: found only {len(symbols)} js_* symbols under "
              f"{', '.join(roots)}. Run it from the repository root.",
              file=sys.stderr)
        return 2
    hits = indented_macro_exports(roots)
    macro = macro_generated_symbols(roots)
    print(f"=== macro item position: {len(macro)} macro-generated exports, all "
          "at column 0")
    if hits:
        print("error: macro invocation(s) naming a `js_*` symbol at an INDENT. "
              "`runtime_symbols` only recognises macro-defined exports at "
              "column 0, so if any of these DEFINES the symbol it is invisible "
              "to every audit here -- which makes each one greener, never "
              "redder:", file=sys.stderr)
        for path, lineno, name, sym in hits:
            print(f"  {path}:{lineno}: {name}!({sym}, ..)", file=sys.stderr)
        print("If it defines an export, move it to column 0 or teach "
              "`_macro_defined_symbols` the shape. If it does not (an assertion "
              "or a format), add the macro to `_NON_DEFINING_MACROS`.",
              file=sys.stderr)
        return 2
    print("=== no indented macro invocation names a runtime symbol")
    return 0


def verify_symbols_against_archives(archives, roots=SYMBOL_ROOTS):
    """Exit status for `--verify-symbols`. 0 clean, 2 if nm sees more."""
    missing = [a for a in archives if not os.path.isfile(a)]
    if missing:
        print("error: no such archive: " + ", ".join(missing), file=sys.stderr)
        return 2
    nm, reader, tried = nm_exported_symbols(archives)
    if len(nm) < 500:
        # Same non-vacuity floor the other audits carry: an empty or
        # unreadable archive would otherwise report a serene clean.
        print(f"error: nm reported only {len(nm)} `js_*` symbols across "
              f"{len(archives)} archive(s). That is not a runtime build, so "
              "this check would pass having compared nothing.", file=sys.stderr)
        for r, n, notes in tried:
            print(f"  {r}: {n} js_* symbol(s)"
                  + (f" ({'; '.join(notes[:2])})" if notes else ""),
                  file=sys.stderr)
        if not tried:
            print("  no symbol reader found: install llvm-nm (rustup component "
                  "add llvm-tools, or LLVM 23) or set PERRY_NM", file=sys.stderr)
        return 2
    print(f"=== verify-symbols: read with {reader}")
    scanner = runtime_symbols(roots)
    table = table_generated_symbols(nm)
    unseen = sorted(nm - scanner - table)
    macro = macro_generated_symbols(roots)
    print(f"=== verify-symbols: nm defines {len(nm)}, scanner sees "
          f"{len(scanner)} ({len(macro)} of them macro-generated), "
          f"{len(table)} come from the native export table")
    if unseen:
        print(f"error: {len(unseen)} symbol(s) the archives DEFINE that the "
              "scanner cannot see. Every consumer of `runtime_symbols` is "
              "blind to them, which makes each audit greener, never redder:",
              file=sys.stderr)
        for sym in unseen:
            print(f"  {sym}", file=sys.stderr)
        print("Widen the scanner to cover the shape that defines them -- do "
              "NOT delete the entries that name them.", file=sys.stderr)
        return 2
    print("=== every symbol the archives define is visible to the scanner")
    return 0


def audit_poll_capable(roots=SYMBOL_ROOTS):
    """Exit status for `--audit-poll-capable`. 0 clean, 2 on a phantom entry.

    Same hazard as `--audit-alloc-re`, in the other direction. `ALLOC_RE`
    decides whether a register HAS a heap-value source; `POLL_CAPABLE_RUNTIME`
    decides whether the window around it is MOVING, which is what
    `gc-root-dominance.yml`'s `--moving-only` arms gate on. An entry that names
    nothing reads as coverage and suppresses nothing, and unlike a dead
    ALLOC_RE alternative it is invisible even to a careful reader, because the
    misspelling is usually a *plausible* name for a real operation.

    Measured when this auditor was written: TEN of twenty-eight entries were
    phantoms, including four separate spellings of "call a JS closure", none of
    which existed. See the block comment on `POLL_CAPABLE_RUNTIME`.
    """
    syms = runtime_symbols(roots)
    # Non-vacuity first, for the same reason `audit_alloc_re` does it: an empty
    # or tiny symbol table would report every entry dead and the verdict would
    # be about the scan.
    if len(syms) < 500:
        print(f"error: found only {len(syms)} `extern \"C\" fn js_*` symbols "
              f"under {', '.join(roots)}. The audit is measuring its own scan, "
              "not POLL_CAPABLE_RUNTIME. Run it from the repository root.",
              file=sys.stderr)
        return 2
    dead = dead_poll_capable(syms)
    print(f"=== POLL_CAPABLE_RUNTIME: {len(POLL_CAPABLE_RUNTIME)} entries vs "
          f"{len(syms)} exported js_* symbols")
    if dead:
        print("error: POLL_CAPABLE_RUNTIME entries that name no runtime symbol:",
              file=sys.stderr)
        for n in dead:
            print(f"  {n}", file=sys.stderr)
        print("An entry that matches nothing cannot classify any window as "
              "MOVING, so it reads as coverage of an operation the "
              "`--moving-only` gate is in fact blind to. Replace it with the "
              "symbol codegen actually emits -- do not just delete it, or the "
              "audit goes green and the hole stays.", file=sys.stderr)
        return 2
    print("=== every entry names an exported runtime symbol")
    return 0


# ------------------------------------------------------- AUDIT: the third one
#
# `--audit-alloc-re` catches an ALLOC_RE alternative that matches nothing.
# `--audit-poll-capable` catches a POLL_CAPABLE_RUNTIME entry that names
# nothing. Both look for a name with no referent. NEITHER looks for a referent
# with no name, and that is the direction #7616 came from.
#
# ## The shape, measured
#
# #7453: `new URL(input, base)` held a raw `*mut StringHeader` from
# `js_url_coerce_string` across the lowering of `base` and across a second
# coercion that allocates. #7453's own fix added `url_coerce_string` to
# `ALLOC_RE` -- the comment there says in as many words *"That gap is why the
# checker did not flag #7453"* -- and stopped one list short. Re-planting that
# exact code and running every mode the gate has (#7616):
#
#   mode                                      clean   sabotaged
#   --moving-only (dominance)                     0           0
#   --unrooted-allocas --moving-only              0           0
#   --stale-registers --moving-only               2           2
#   --statepoints --moving-only  (the NATIVE      2           2
#     lowering, #7663's mode, the one that ships)
#   --stale-registers        (no --moving-only)  24          35
#   --statepoints            (no --moving-only)  15          21
#
# Every GATED arm is blind and both UNFILTERED arms see it. `ALLOC_RE` decides
# whether a register HAS a heap-value source; `POLL_CAPABLE_RUNTIME` decides
# whether the window around it is MOVING, and `--moving-only` -- which is what
# all four gated arms run -- drops everything the second list cannot classify.
# Adding this ONE name takes the sabotaged arm to 13 and 8 respectively, and
# leaves the clean arm at 2 and 2. The bug was catchable by a one-line list
# entry for the entire time the gate was believed to cover it.
#
# ## Why this is an inconsistency and not a coverage decision
#
# The audit below does NOT assert "every poll-capable runtime symbol must be
# listed". That is a coverage question with its own hit count (297 exported
# symbols call a POLL_CAPABLE_RUNTIME symbol directly), and deciding it belongs
# in a change that can measure the new reports -- the same reasoning ALLOC_RE's
# deleted `bigint_\w+_op` alternative records.
#
# It asserts something narrower and purely internal: **the checker's two lists
# must not disagree about the same symbol.** If ALLOC_RE says a call's result
# is a heap value the checker must track, and the runtime shows that same call
# invoking something POLL_CAPABLE_RUNTIME already grants can re-enter JS or run
# a moving minor, then the checker knows both halves and refuses to put them
# together. There is no judgement to make: the premise for listing it is the
# premise it already granted the callee.
#
# ## One-sided in the safe direction, twice
#
# * The reach relation is DIRECT calls only, not a fixpoint through the
#   runtime's internal Rust functions. That under-approximates -- a wrapper two
#   levels deep is missed -- so the audit can fail to report, never falsely
#   report. Widening it to a fixpoint needs a Rust call graph, which is a
#   different tool.
# * Line comments and string literals are stripped before the scan, because a
#   premise extracted from a comment is a phantom in the same way a
#   POLL_CAPABLE_RUNTIME entry naming nothing is. Measured: stripping removed
#   exactly one false hit from the first run of this audit.
#
# And the remedy is safe in the checker's own stated direction: "a name that is
# in fact not an allocation costs a false positive to triage, while a missing
# one costs a shipped use-after-free".

_RUNTIME_CALL_RE = re.compile(r"\b(js_\w+)\s*\(")
_LINE_COMMENT_RE = re.compile(r"//[^\n]*")
_STRING_LIT_RE = re.compile(r'"(?:[^"\\]|\\.)*"')


def _strip_noncode(text):
    """Line comments and string literals removed, so a name mentioned in prose
    cannot become a premise. Block comments are left alone deliberately: they
    nest, a regex cannot match them, and a half-correct stripper that ate the
    wrong span would drop real code."""
    return _STRING_LIT_RE.sub('""', _LINE_COMMENT_RE.sub("", text))


def _balanced_body(src, start):
    """The `{...}` block beginning at or after `start`, or None."""
    open_at = src.find("{", start)
    if open_at < 0:
        return None
    depth = 0
    i = open_at
    while i < len(src):
        c = src[i]
        if c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if depth == 0:
                return src[open_at:i + 1]
        i += 1
    return None


def runtime_symbol_bodies(roots=SYMBOL_ROOTS):
    """`js_* -> [body]` for every `extern "C" fn js_*` the runtime exports.

    A symbol can appear more than once (per-platform `cfg` variants), so the
    value is a list and every body is scanned.
    """
    bodies = defaultdict(list)
    for root in roots:
        if not os.path.isdir(root):
            continue
        for dirpath, _dirs, files in os.walk(root):
            for name in files:
                if not name.endswith(".rs"):
                    continue
                with open(os.path.join(dirpath, name),
                          encoding="utf-8", errors="replace") as fh:
                    src = fh.read()
                for m in _EXTERN_C_FN_RE.finditer(src):
                    body = _balanced_body(src, m.end())
                    if body is not None:
                        bodies[m.group(1)].append(_strip_noncode(body))
                # A macro-generated export has no per-symbol body here: the body
                # lives ONCE, inside the macro definition. Attribute that
                # definition's text to every symbol the macro generates, so the
                # call-graph walk sees the calls it makes instead of treating it
                # as a leaf that reaches nothing -- which is the same silent
                # under-count in a different coat.
                for sym, body in _macro_function_bodies(src):
                    bodies[sym].append(_strip_noncode(body))
                for sym in _macro_defined_symbols(src):
                    for macro_body in _macro_rule_bodies(src):
                        bodies[sym].append(macro_body)
    for name, body in _c_symbol_bodies(roots):
        bodies[name].append(body)
    if roots == SYMBOL_ROOTS:
        for name, body in codegen_birth_bodies().items():
            # Normalize LLVM call spelling for the runtime call-graph reader.
            bodies[name].append(re.sub(r"@(js_\w+)\(", r"\1(", body))
    return bodies


def runtime_direct_callees(bodies):
    """`js_* -> {js_* it calls directly}`, self-edges dropped."""
    out = {}
    for sym, texts in bodies.items():
        called = set()
        for text in texts:
            called.update(_RUNTIME_CALL_RE.findall(text))
        called.discard(sym)
        out[sym] = called
    return out


def poll_reaching_runtime_symbols(callees, poll):
    """Exported symbols that reach a poll-capable one, transitively.

    A FIXPOINT, not one hop, and the difference is not academic: the first run
    of this audit was one-hop, its 52 names were added, and re-running found 10
    MORE that reached through one of the 52. An audit that has to be run in a
    loop until it stops finding things is an audit that reports an arbitrary
    prefix of its own answer.
    """
    reaching = {s for s in callees if callees[s] & poll}
    changed = True
    while changed:
        changed = False
        for sym, called in callees.items():
            if sym in reaching or sym in poll:
                continue
            if called & (reaching | poll):
                reaching.add(sym)
                changed = True
    return reaching


def poll_reach_gaps(bodies, poll_capable=None):
    """`[(sym, [callees on the path])]` for every ALLOC_RE symbol that reaches
    a poll-capable one and is not itself listed. Sorted, so the report and the
    remedy are stable across runs."""
    poll = POLL_CAPABLE_RUNTIME if poll_capable is None else poll_capable
    callees = runtime_direct_callees(bodies)
    reaching = poll_reaching_runtime_symbols(callees, poll)
    gaps = []
    for sym in sorted(callees):
        if sym in poll or not ALLOC_RE.match(sym) or sym not in reaching:
            continue
        # Name the direct edge if there is one, otherwise the intermediate the
        # reach goes through. The remedy is the same either way, but a reader
        # checking the premise needs somewhere to start.
        hit = sorted(callees[sym] & poll) or sorted(callees[sym] & reaching)
        gaps.append((sym, hit))
    return gaps


def audit_poll_reach(roots=SYMBOL_ROOTS, bodies=None):
    """Exit status for `--audit-poll-reach`. 0 clean, 2 on a disagreement.

    `bodies` is an injection point for `--self-test`, which has to be able to
    drive both non-vacuity floors without a runtime checkout that satisfies
    neither.
    """
    if bodies is None:
        bodies = runtime_symbol_bodies(roots)
    # Non-vacuity, for the same reason the other two audits do it -- and here
    # it needs TWO floors, because this audit has two ways to measure its own
    # scan instead of the lists. Too few symbols means the walk missed the
    # crates; too few call EDGES means the body extractor returned empty or
    # truncated bodies, which would report a serene zero over nothing.
    if len(bodies) < 500:
        print(f"error: found only {len(bodies)} `extern \"C\" fn js_*` bodies "
              f"under {', '.join(roots)}. The audit is measuring its own scan, "
              "not the lists. Run it from the repository root.", file=sys.stderr)
        return 2
    callees = runtime_direct_callees(bodies)
    exported = set(bodies)
    with_edges = sum(1 for s in callees if callees[s] & exported)
    if with_edges < 100:
        print(f"error: only {with_edges} exported symbols were seen calling "
              "another exported one. `_balanced_body` is returning empty or "
              "truncated bodies, so this audit would report clean having "
              "inspected nothing.", file=sys.stderr)
        return 2
    gaps = poll_reach_gaps(bodies)
    print(f"=== poll reach: {len(bodies)} exported symbols, {with_edges} with "
          f"an intra-runtime call edge, "
          f"{sum(1 for s in bodies if ALLOC_RE.match(s))} matched by ALLOC_RE")
    if gaps:
        print("error: ALLOC_RE symbols that CALL a POLL_CAPABLE_RUNTIME symbol "
              "but are not in POLL_CAPABLE_RUNTIME:", file=sys.stderr)
        for sym, hit in gaps:
            print(f"  {sym:<48s} -> {', '.join(hit[:3])}", file=sys.stderr)
        print("The checker knows this call's result is a heap value it must "
              "track (ALLOC_RE) and knows the thing it calls can re-enter JS "
              "or run a moving minor (POLL_CAPABLE_RUNTIME), and refuses to "
              "put the two together: a window whose only collection point is "
              "one of these classifies MOVING: no, so every `--moving-only` "
              "arm -- which is every gated arm, in all four modes -- drops it. "
              "That is #7616 exactly. Add the symbol to POLL_CAPABLE_RUNTIME.",
              file=sys.stderr)
        return 2
    print("=== no ALLOC_RE symbol reaches a poll-capable one unlisted")
    return 0


# Bit-level / identity producers a heap address flows through unchanged.
#
# Matched on the instruction's OPCODE (and, for the integer ops, its type), never
# as a substring of the line. The substring form was correct only by accident:
# `xor i64` -- the NaN-box re-tag, and the handle derivation
# `bits ^ POINTER_TAG` that `root_reload.rs` treats as transparent -- was
# tracked solely because the text "or i64" occurs inside it, and any line whose
# REGISTER NAMES contained "phi", "select" or "bitcast" was taken for a
# transparent op and skipped as a use. Deleting the word "or" from the old tuple
# would have made every xor-derived stale handle invisible with every self-test
# still green; `self_test()` now carries the xor fixtures that turn red instead.
TRANSPARENT_OPS = ("or i64", "and i64", "xor i64", "add i64", "sub i64",
                   "bitcast", "inttoptr", "ptrtoint", "select", "phi")
# `%r = <opcode> <first type token>`: the two tokens a TRANSPARENT_OPS entry
# names. No flags are skipped: `add nuw i64` was never matched by "add i64"
# and still is not, so the change widens nothing but the xor it names.
_OPCODE_RE = re.compile(r"^\s*%[\w.$-]+\s*=\s*([a-z]+)\s+(\S+)")


# opcode -> the type it must carry ("" = any), derived from TRANSPARENT_OPS
# once: this predicate runs for every instruction of every closure walk.
_TRANSPARENT_TYPE = {op.partition(" ")[0]: op.partition(" ")[2] for op in TRANSPARENT_OPS}


def rhs_is_transparent(text):
    """Is `text` (a whole instruction, `%r = ...`) one of TRANSPARENT_OPS?"""
    m = _OPCODE_RE.match(text)
    if not m:
        return False
    want_ty = _TRANSPARENT_TYPE.get(m.group(1))
    return want_ty is not None and (not want_ty or m.group(2) == want_ty)
TRANSPARENT_CALLS = {"js_ctor_return_override"}
# Calls that ROOT their argument (protecting it from that point on).
ROOTING_CALLS = {"js_gc_temp_root_push", "js_gc_temp_root_set"}


def operand_regs(text):
    """SSA registers referenced on the right-hand side of an instruction."""
    body = text.split(" = ", 1)[-1] if " = " in text else text
    return set(re.findall(r"%([\w.$]+)", body))


def is_transparent(ins):
    if ins.callee in TRANSPARENT_CALLS:
        return True
    if ins.callee is not None:
        return False
    return rhs_is_transparent(ins.text)


def provenance(def_of, reg, limit=64):
    """Walk back from `reg` through bit-level/identity producers to the
    instructions that actually MATERIALIZE the value (calls and loads)."""
    origins = []
    seen = set()
    q = deque([reg])
    while q and len(seen) < limit:
        r = q.popleft()
        if r in seen:
            continue
        seen.add(r)
        d = def_of.get(r)
        if d is None:
            continue
        if is_transparent(d):
            q.extend(operand_regs(d.text))
            continue
        if d.callee is not None or " load " in d.text or d.text.strip().startswith("%") and "= load" in d.text:
            origins.append(d)
    return origins


def uses(text, regs):
    """Does `text` reference any of `regs` as a whole SSA operand?
    (`%r1` must NOT match `%r16` -- a substring test silently taints the
    entire rest of the function.)"""
    # Absence of every literal spelling proves absence of whole tokens too.
    # For small chains this avoids tokenizing enormous gc-live bundles whose
    # managed references do not include the untracked value under inspection.
    # A prefix hit still goes through the exact token-boundary check below.
    if len(regs) <= 4 and not any("%" + r in text for r in regs):
        return False
    # Every parsed SSA name uses [\w.$]+. Scan once rather than compiling
    # one dynamic regex per candidate (large phi chains churn re's cache).
    # Keep the whole text, including the LHS, exactly as the prior lookup did.
    return any(r in regs for r in re.findall(r"%([\w.$]+)", text))


def is_collecting(callee):
    if callee is None:
        return False
    if callee in NONCOLLECTING:
        return False
    if callee.startswith("llvm."):
        return False
    return True


# ------------------------------------------------- interprocedural poll reach

# Runtime helpers that re-enter compiled JS (and therefore its back-edge polls).
#
# The COERCION family is the half of this set that is easy to leave out, and
# leaving it out is what kept `--moving-only` blind to #7154's `/re/.test(s)`
# residual even once `ALLOC_RE` had been widened to recognise `js_regexp_new`.
# A coercion does not *look* like a call into user code, but ToPrimitive is
# exactly that: `js_jsvalue_to_string_coerce` runs `to_string_method_impl(…,
# skip_to_primitive = false)`, which consults `[Symbol.toPrimitive]`, then
# `toString`, then `valueOf` — arbitrary JS, with its own loop back-edge polls.
# `js_string_coerce`'s own doc comment already said so ("a `POINTER_TAG` object
# routes through `js_jsvalue_to_string`, which can invoke a user `toString` /
# `valueOf`"); the checker just never read it.
#
# This matters more than the raw-count modes suggest, because `--moving-only`
# is the mode the `gc-root-dominance.yml` gate runs. A source the gate cannot
# classify as reaching a moving minor is a source the gate cannot fail on.
#
# ## The property-GET hole (#7154 follow-up)
#
# Membership here is by EXACT emitted symbol, and that is the trap. The set
# carried `js_object_get_field_by_name` and `js_object_set_field_by_name` as a
# matched pair, which reads like symmetric coverage of property access. It is
# not. Codegen emits `js_object_set_field_by_name` verbatim (27 call sites in
# perry-codegen, 205 in the gate's own corpus) but never emits
# `js_object_get_field_by_name` at all — the GET side lowers to
# `js_object_get_field_by_name_f64`, `js_object_get_field_ic_miss` and
# `js_typed_feedback_object_get_field_by_name_f64` (1324 / 532 / 556 calls in
# the same corpus), and not one of those three was in this set. So every
# property SET classified `MOVING: YES` and every property GET classified
# `MOVING: no`, which is the asymmetry that put "as of this writing all five
# violations the gate reports are `MOVING: YES via js_object_set_field_by_name`"
# in docs/src/internals/gc-rooting-invariant.md and left the GET half unread.
#
# Measured on the gate corpus at the commit that added these six names: 55
# `--stale-registers` uses have an emitted property-GET helper in their window
# and 31 of them classified `MOVING: no`, so `--moving-only` dropped all 31 —
# including a shape at zod's `clone` that faults deterministically when run.
# The run and the checker disagreed and the checker was wrong.
#
# The premise for each addition is the SAME premise the set already grants
# `js_object_get_field_by_name`: it runs a user getter through a transmuted
# function pointer (`get_field_by_name.rs:1064-1067`) and routes a registered
# Proxy to `js_proxy_get` (`get_field_by_name.rs:84`) — arbitrary JS, with its
# own back-edge polls. Each name below is an entry point that reaches it:
#
#   js_object_get_field_by_name_f64             ic_miss.rs:29  -> _by_name
#   js_object_get_field_by_name_boxed           ic_miss.rs:81,86 -> _f64
#   js_object_get_field_by_property_id_f64      ic_miss.rs:123 -> _f64
#   js_object_get_field_ic_miss                 ic_miss.rs:228,275 -> _by_name
#                                               ic_miss.rs:252 -> js_proxy_get
#   js_object_get_field_ic                      ic_miss.rs:526,561 -> _f64,
#                                               ic_miss.rs:544 -> _ic_miss
#   js_typed_feedback_object_get_field_by_name_f64
#                                               typed_feedback.rs:992 -> _f64
#
# `js_object_get_field_by_name` STAYS. It is a real exported symbol
# (`--audit-poll-capable` checks that), the runtime calls it internally, and a
# future lowering may emit it directly; removing it would be a narrowing bought
# for nothing. The bug was never that it was listed — it was that listing it
# read as covering the GET side when nothing in the corpus matched it.
#
# ## The ten names that were not symbols at all
#
# Auditing the set the way `--audit-alloc-re` audits ALLOC_RE found that TEN of
# its twenty-eight entries matched no `extern "C" fn js_*` anywhere in
# perry-runtime or perry-stdlib: `js_apply_function`, `js_array_for_each`,
# `js_array_sort`, `js_call_closure`, `js_call_value`, `js_function_call`,
# `js_invoke_closure`, `js_object_get_property`, `js_object_set_property`,
# `js_string_replace`. Extrapolated spellings, exactly like `regexp_alloc\w*`
# and the eight other dead ALLOC_RE alternatives, and with the same effect: the
# set LOOKED like it covered "call a JS closure" behind four separate entries
# and covered it zero times. The real closure-call entry points
# (`js_closure_callN`, 186 call sites in the gate corpus) were never in it, so
# a value held live across a plain JS function call classified `MOVING: no` —
# the most obviously poll-capable operation there is. `RECEIVER_SINKS` in this
# same file already spelled it `closure_call\w*`, so the correct name was three
# hundred lines away the whole time.
#
# Each phantom is replaced by the emitted symbol that carries the premise the
# phantom asserted, never deleted outright — dropping the fake name without the
# real one would keep the audit green and leave the hole:
#
#   js_call_closure / js_invoke_closure / js_function_call / js_apply_function
#       -> js_closure_call0..16, js_closure_call_array,
#          js_closure_call_apply_with_spread   (closure/dispatch/calln.rs:33 —
#          invokes a JS closure; nothing is more poll-capable than this)
#   js_call_value  -> js_native_call_value     (closure/dispatch/value_call.rs:17
#          — calls a value as a function, incl. the Proxy `apply` trap)
#   js_array_sort  -> js_array_sort_default, js_array_sort_with_comparator
#          (array/sort.rs:542,635 — the comparator is user JS)
#   js_array_for_each -> js_typed_array_for_each  (typedarray/iterate.rs:137)
#   js_object_get_property / js_object_set_property
#       -> js_object_get_property_key, js_object_set_property_key,
#          js_object_set_property_key_method  (object/property_key.rs:154,210,257
#          — ToPropertyKey coercion, then `js_object_get_field_by_name`)
#   js_string_replace -> the four `_fn` variants, which take a user replacer
#          callback (regex/replace_expand.rs:277 and siblings). The `_dyn` and
#          plain variants are a separate coverage decision with their own hit
#          count and are deliberately NOT folded in here — same reasoning as
#          ALLOC_RE's deleted `bigint_\w+_op`.
POLL_CAPABLE_RUNTIME = {
    # These wrappers inherit coercion / splitter callback collection points.
    "js_string_replace_all_js", "js_string_split",
    # Null-raw birth calls reach js_inline_arena_slow_alloc, which can collect.
    # Non-null fast calls carry a call-site gc-leaf-function attribute; the
    # symbol itself must never be classified as noncollecting.
    "perry_birth_class", "perry_birth_empty_array", "perry_birth_empty_array_16",
    "perry_birth_empty_array_n",
    "js_inline_arena_slow_alloc",
    "js_call_function",
    # Calling a JS closure. The four names this replaces
    # (`js_call_closure`, `js_invoke_closure`, `js_function_call`,
    # `js_apply_function`) were not symbols; these are.
    # ... every JS-call entry point, read from `perry_abi::JS_CALL_ENTRIES`
    # (added below) so a new entry cannot be missing here.
    "js_object_get_property_key", "js_object_set_property_key",
    "js_object_set_property_key_method",
    "js_object_get_field_by_name", "js_object_set_field_by_name",
    # The property-GET dispatch codegen ACTUALLY emits. See the block comment
    # above for the reach proof behind each one.
    "js_object_get_field_by_name_f64", "js_object_get_field_by_name_boxed",
    "js_object_get_field_by_property_id_f64",
    # Current emitted receiver-layout reads. The raw and site-memo slow
    # paths call user getters or get_field_miss; boxed entrances delegate to
    # those paths or the coercing non-pointer read. All can re-enter JS.
    "js_object_get_field_slow", "js_object_get_field_site_slow",
    "js_object_get_field_value", "js_object_get_field_value_site",
    "js_object_get_field_nonptr",
    "js_typed_feedback_object_get_field_by_name_f64",
    "js_array_sort_default", "js_array_sort_with_comparator",
    "js_array_map", "js_array_filter", "js_typed_array_for_each",
    "js_array_reduce", "js_json_stringify",
    # Array.prototype.with on a typed receiver delegates to TypedArray.prototype.with,
    # whose element store runs ToNumber/ToBigInt on the value (user valueOf).
    "js_array_with",
    # Buffer / typed-array construction FROM another collection. Each of these
    # is matched by ALLOC_RE (its result is a heap value the checker tracks)
    # AND reaches an element read that is already poll-capable, so `--audit-
    # poll-reach` reported the pair and refused to let a window whose only
    # collection point is one of them classify `MOVING: no`:
    #
    #   js_uint8array_new            -> js_typed_array_get, js_uint8array_from_array
    #   js_typed_array_new_from_array-> js_array_get_f64
    #   js_buffer_from_array         -> js_array_get_f64
    #   js_buffer_from_args          -> js_buffer_from_value
    #   js_buffer_from_value         -> js_buffer_from_array
    #   js_buffer_alloc_fill_value   -> js_buffer_from_value
    #
    # The reads are the reach proof: a source element can be an accessor or a
    # Proxy `get` trap, i.e. user JS, and the per-element loop allocates the
    # destination as it goes. `Buffer.from(arr)` / `new Uint8Array(arr)` are
    # therefore collection points like any other element-reading builtin.
    "js_uint8array_new", "js_typed_array_new_from_array",
    "js_buffer_from_args", "js_buffer_from_array", "js_buffer_from_value",
    "js_buffer_alloc_fill_value",
    # These read the sequence of Blob parts, whose iterator is user JS.
    "js_blob_new", "js_file_new",
    "js_string_replace_regex_fn", "js_string_replace_string_fn",
    "js_string_replace_all_regex_fn", "js_string_replace_all_string_fn",
    "js_promise_run_microtasks", "js_gc_loop_safepoint",
    # ToPrimitive / ToString / ToNumber: every one of these dispatches a user
    # `[Symbol.toPrimitive]` / `toString` / `valueOf` on an object operand.
    "js_to_primitive",
    "js_jsvalue_to_string", "js_jsvalue_to_string_coerce",
    "js_jsvalue_to_string_method", "js_jsvalue_to_string_radix",
    "js_string_coerce", "js_string_coerce_method_this",
    "js_number_coerce", "js_number_from_value", "js_object_coerce",
    # Full string argument coercion/validation can invoke user code. The
    # number/string-only entries used after coercion are deliberately absent.
    "js_string_index_to_i32", "js_string_end_index_to_i32", "js_string_number_coerce",
    "js_string_search_value_to_string", "js_string_resolve_collator_args",
    # #10762: the NaN-box-returning twins the `String(x)`, `${x}` and
    # `x.toString()` lowerings call instead. Each forwards every non-number,
    # non-string argument to its pointer-returning original above, so each can
    # run the same user `toString` / `valueOf`.
    "js_string_coerce_box", "js_template_string_coerce_box",
    "js_jsvalue_to_string_method_box",
    # ---------------------------------------------------------------- #7616
    #
    # The 52 symbols `--audit-poll-reach` found, and the reason they are one
    # block rather than filed among the families above: they were not found by
    # reading, they were found by asking the checker's own two lists whether
    # they agreed about the same symbol. Each one is matched by ALLOC_RE — the
    # checker already treats its result as a heap value it must track — and
    # each one's runtime body CALLS something already in this set. The premise
    # for listing it is the premise this set already granted its callee, so
    # there is no per-name judgement to record beyond the callee named in the
    # audit's output.
    #
    # `js_url_coerce_string` is the one #7616 measured: re-planting #7453's
    # code made every gated arm report 0 without it and 13 / 8 with it.
    "js_arguments_object_alloc",
    "js_array_clone", "js_array_flatMap",
    "js_array_to_sorted_default", "js_array_to_sorted_with_comparator",
    "js_bigint_from_f64",
    "js_boxed_number_new", "js_boxed_string_new",
    "js_broadcast_channel_new", "js_broadcast_channel_new_counted",
    "js_worker_threads_broadcast_channel_new",
    "js_create_namespace",
    # #10508: `new EventEmitter(opts)` reads `opts.captureRejections` (a
    # getter can run) and the AsyncResource form runs the subclass init.
    "js_event_emitter_async_resource_object_new", "js_event_emitter_object_new",
    "js_event_target_new",
    "js_iterator_to_array",
    "js_new_function_construct", "js_new_function_construct_with_new_target",
    "js_node_stream_duplex_new", "js_node_stream_readable_new",
    "js_node_stream_writable_new",
    # NX-STREAMS-GC P2a: the constructor reads the source option getters
    # (start/pull/cancel/type/highWaterMark), which can run user JS.
    "js_readable_stream_new_from_source_object",
    "js_object_assign_one", "js_object_assign_validate_target",
    "js_object_entries", "js_object_values",
    "js_object_from_entries", "js_object_group_by",
    "js_object_get_own_property_descriptor",
    "js_object_get_own_property_descriptors",
    "js_promise_new_with_executor",
    "js_proxy_construct", "js_proxy_revocable",
    "js_regexp_construct",
    "js_request_new_from_init", "js_request_new_from_input",
    "js_string_concat_chain", "js_string_concat_value",
    "js_string_normalize", "js_string_pad_fill", "js_string_repeat",
    # The `_dyn` half of the replace family. The block comment above deferred
    # these as "a separate coverage decision with their own hit count"; the
    # audit answers it — each one calls `js_string_coerce`, which is already
    # here, so the deferral was about a premise this set had already granted.
    "js_string_replace_regex_dyn", "js_string_replace_string_dyn",
    "js_string_replace_search_dyn",
    "js_string_replace_all_regex_dyn", "js_string_replace_all_string_dyn",
    "js_string_replace_all_search_dyn",
    "js_suppressed_error_new",
    "js_symbol_new",
    "js_text_decoder_new",
    "js_url_coerce_base", "js_url_coerce_string",
    "js_value_to_string_method_arg",
    "js_value_to_string_with_encoding",
    "js_value_to_string_with_encoding_or_radix",
    "js_writable_stream_new_from_sink_object",
    "js_writable_stream_new_with_sink_type",
    "js_ws_server_new",
    # The second wave, and the reason `poll_reaching_runtime_symbols` is a
    # fixpoint rather than one hop: every one of these reaches a poll-capable
    # operation THROUGH one of the names above, or through a shared helper
    # (`js_array_length` on a Proxy runs the trap; `js_string_index_to_i32`
    # coerces). A one-hop audit reported the block above, went green, and left
    # these — an audit that must be re-run in a loop reports an arbitrary
    # prefix of its own answer.
    "js_array_from_arraylike_holey_value", "js_array_from_async",
    "js_array_from_value", "js_array_like_to_array",
    "js_dom_exception_new",
    "js_map_from_iterable", "js_set_from_iterable",
    "js_new_function_construct_apply", "js_new_function_construct_apply_text",
    "js_node_sqlite_database_sync_new",
    # Bun.SQL's constructor invokes the user-provided `onconnect` callback
    # through `js_closure_call1`, so callers must treat the returned client as
    # potentially moved even though construction usually stays synchronous.
    "js_bun_sql_new",
    "js_node_stream_passthrough_new", "js_node_stream_transform_new",
    "js_object_create_with_props",
    "js_object_entries_value", "js_object_values_value",
    "js_object_get_own_property_names", "js_object_keys",
    "js_object_keys_value",
    "js_reflect_construct", "js_regexp_construct_call",
    "js_string_concat_box",
    "js_string_from_char_code_array",
    "js_string_index_get_boxed", "js_string_index_get_number", "js_string_substr",
    "js_super_construct_apply",
    # Class-chain form of the above: it runs the parent constructor through
    # js_class_value_super_construct_site, i.e. user JS.
    "js_class_super_construct_apply",
    "js_tty_write_stream_new",
    "js_vm_synthetic_module_new",
    "js_writable_stream_new",
    # The third wave, reported by `--audit-poll-reach` and unfixed long enough
    # to matter: that step has been the FIRST failing step of every scheduled
    # `gc-root-dominance` run on `main` since 2026-08-15, and it runs before the
    # compiler build, so none of the four gated arms below it executed for ten
    # days. Two rooting regressions landed inside that window (#8809). A gate
    # that cannot reach its own subject is hazard 4 with an extra step.
    #
    # Each is the audit's own premise, one hop each:
    #   js_builtin_subclass_construct -> js_new_function_construct_with_new_target
    #       (object/class_registry/construct/class_return.rs — runs a user
    #       subclass constructor; nothing is more poll-capable)
    #   js_tls_create_secure_context  -> js_tls_secure_context_new  (tls.rs:1155,
    #       a pure delegate)
    #   js_tls_secure_context_new     -> js_object_set_field_by_name (tls.rs:1160,
    #       reads the caller's options object and writes the result)
    "js_builtin_subclass_construct",
    "js_tls_create_secure_context", "js_tls_secure_context_new",
    # Fourth wave. #8965 added `js_string_concat_value_box` on 2026-08-28 —
    # AFTER #8823 cleared the third wave — and the audit went red again the
    # same day, which is the recurrence this list is designed to catch rather
    # than a new kind of problem.
    #
    # It is the exact analogue of `js_string_concat_box` above: an SSO fast arm
    # that returns content-stable bits, then `js_string_concat_value(prefix,
    # value)` as the fallback (string/concat.rs:496) — and that callee is
    # already listed. So the entry is an omission at introduction, not a
    # judgement call.
    "js_string_concat_value_box",
    # #9514's per-site concat cache: `js_string_concat_site_value` calls
    # `js_string_concat_value_box` on its miss path, so it can allocate and
    # re-enter a moving minor exactly like its callee (the #7616 shape).
    "js_string_concat_site_value",
    # JST slice 3: the literal-operand concat entries. `js_string_concat_parts`
    # takes the collecting allocation (and the general arm's ToString) like
    # `js_string_concat_chain`; `js_string_concat_lit_value_box` is the
    # literal-prefix twin of `js_string_concat_value_box`.
    "js_string_concat_parts", "js_string_concat_lit_value_box",
    # JST slice 4: the count-specialized forms of `js_string_concat_parts`.
    "js_string_concat_parts_2", "js_string_concat_parts_3",
    "js_string_concat_parts_4", "js_string_concat_parts_5",
    # `js_private_brand_add` is the referent-with-no-name that NEITHER audit can
    # ask for: `--audit-poll-reach` only walks symbols `ALLOC_RE` matches, and
    # `js_private_brand_add` matches no alloc/new/create convention, so the one
    # instrument built for this hole is structurally blind to it. It reaches
    # `js_object_set_field_by_name` in three lines
    # (object/field_get_set/ic_miss.rs), and its own body states the premise
    # outright — "the marker-key allocation can evacuate both the receiver and
    # any live value" — which is why it opens a `RuntimeHandleScope` before
    # deriving raw pointers. Without this entry the window `new C()` opens
    # around it classified `MOVING: no` and every `--moving-only` arm dropped
    # the #8809 instance-handle violation, exactly the way the emitted
    # property-GET helpers were dropped before #7284.
    #
    # Measured when added: the ONLY window this reclassifies over the curated
    # corpus is that one, which the same PR fixes in
    # `lower_call/new/instance.rs::construction_runs_user_code`.
    "js_private_brand_add",
    # Fifth wave, one hop each, the audit's own premise:
    #   js_object_assign_fresh -> js_object_assign_one  (object/assign.rs: the
    #       spread / Object.assign birth copies through the listed per-source
    #       copy, which runs the source's getters)
    #   js_array_flat_depth    -> js_number_coerce  (array/flat_clone.rs:
    #       ToIntegerOrInfinity(depth) runs a user valueOf, and
    #       ArraySpeciesCreate may run a user constructor)
    #   js_array_flat          -> js_array_flat_depth  (a pure delegate)
    #   js_array_to_spliced    -> js_number_coerce  (array/immutable.rs:
    #       ToIntegerOrInfinity(start / skipCount) runs a user valueOf)
    "js_object_assign_fresh",
    "js_array_flat", "js_array_flat_depth",
    "js_array_to_spliced",
    #   js_web_socket_new -> js_template_string_coerce  (object/websocket_global.rs:
    #       ToString of the url and of each protocol runs a user toString, and a
    #       protocols iterable runs its iterator)
    "js_web_socket_new",
    # Runs the body of the module that an `import()` names.
    "js_module_dynamic_import_evaluate",
    "js_async_module_deferred_evaluate",
    "js_async_module_import_defer",
}


def _js_call_entries():
    """`perry_abi::JS_CALL_ENTRIES` — the runtime entry points emitted code
    calls to run a JS function. Read from the ABI crate, the one list both
    sides compile against; an empty read is an error, never an empty set."""
    abi = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../..",
                       "crates", "perry-abi", "src", "lib.rs")
    with open(abi, encoding="utf-8") as fh:
        text = fh.read()
    m = re.search(r"pub const JS_CALL_ENTRIES:[^=]*=\s*\[(.*?)\];", text, re.S)
    names = re.findall(r'"([A-Za-z0-9_]+)"', m.group(1)) if m else []
    if not names:
        raise SystemExit("gc_root_dominance_check: perry_abi::JS_CALL_ENTRIES not found")
    return set(names)


POLL_CAPABLE_RUNTIME |= _js_call_entries()


def compute_poll_reaching(all_funcs):
    """Names of compiled functions that can transitively reach a moving-minor
    safepoint (`js_gc_loop_safepoint`) or a runtime helper that re-enters JS."""
    callees = {}
    for f in all_funcs:
        cs = set()
        for b in f.blocks:
            for ins in f.insns[b]:
                if ins.callee:
                    cs.add(ins.callee)
        callees[f.name] = cs
    polls = set()
    for name, cs in callees.items():
        if cs & POLL_CAPABLE_RUNTIME:
            polls.add(name)
    changed = True
    while changed:
        changed = False
        for name, cs in callees.items():
            if name in polls:
                continue
            if cs & polls:
                polls.add(name)
                changed = True
    return polls, set(callees)


# ------------------------------------------------------- dominance & windows

def dominators(f):
    """Cooper/Harvey/Kennedy iterative dominators. Returns idom map."""
    if not f.blocks:
        return {}
    entry = f.blocks[0]
    # reverse postorder
    order = []
    seen = set()

    def dfs(b):
        stack = [(b, iter(sorted(f.succs[b])))]
        seen.add(b)
        while stack:
            node, it = stack[-1]
            advanced = False
            for s in it:
                if s in f.insns and s not in seen:
                    seen.add(s)
                    stack.append((s, iter(sorted(f.succs[s]))))
                    advanced = True
                    break
            if not advanced:
                order.append(stack.pop()[0])

    dfs(entry)
    rpo = list(reversed(order))
    pos = {b: i for i, b in enumerate(rpo)}
    idom = {entry: entry}

    def intersect(a, b):
        while a != b:
            while pos[a] > pos[b]:
                a = idom[a]
            while pos[b] > pos[a]:
                b = idom[b]
        return a

    changed = True
    while changed:
        changed = False
        for b in rpo:
            if b == entry:
                continue
            new = None
            for p in f.preds[b]:
                if p not in pos or p not in idom:
                    continue
                new = p if new is None else intersect(p, new)
            if new is not None and idom.get(b) != new:
                idom[b] = new
                changed = True
    return idom


def dominates(idom, a, b):
    if a == b:
        return True
    cur = b
    while cur in idom and idom[cur] != cur:
        cur = idom[cur]
        if cur == a:
            return True
    return False


def between_blocks(f, a_blk, b_blk, killed=frozenset()):
    """Blocks strictly between a_blk and b_blk on some path that does NOT
    re-enter a_blk (so a loop back-edge round trip is not counted -- that is a
    different dynamic instance of the value).

    `killed` is a set of `(pred, succ)` CFG edges no path may take: the
    phi edges along which the value being checked is REPLACED rather than
    carried (#11604, see `phi_replacing_edges`). Empty by default, which is
    every caller except the bind-anchored window."""
    if a_blk == b_blk:
        return set()
    fwd = set()
    q = deque(s for s in f.succs[a_blk]
              if s in f.insns and s != a_blk and (a_blk, s) not in killed)
    while q:
        x = q.popleft()
        if x in fwd:
            continue
        fwd.add(x)
        if x == b_blk:
            continue          # sink: do not expand past the bind
        for s in f.succs[x]:
            if s in f.insns and s != a_blk and (x, s) not in killed:
                q.append(s)
    bwd = set()
    q = deque(p for p in f.preds[b_blk]
              if p in f.insns and p != a_blk and (p, b_blk) not in killed)
    while q:
        x = q.popleft()
        if x in bwd:
            continue
        bwd.add(x)
        if x == b_blk:
            continue
        for p in f.preds[x]:
            if p in f.insns and p != a_blk and (p, x) not in killed:
                q.append(p)
    return (fwd & bwd) - {a_blk, b_blk}


def phi_replacing_edges(f, def_of, origin_reg, chain):
    """CFG edges along which the value `origin_reg` produced is REPLACED on
    its way to the bound register, rather than carried to it (#11604).

    `chain` is the bound register's backward transparent closure. A `phi` on
    it merges several values; on an incoming edge whose operand is NOT
    derived from `origin_reg` (another register, or a constant), the join
    yields that other value, so a collection on a path that enters the join
    only through such an edge happens while the slot is about to receive
    something else -- not `origin_reg`'s pointer. Counting it anyway is the
    loose-direction over-approximation #7664 already removed from the
    `--statepoints` mode (`_cast_closure`'s `phi_all_edges` and
    `_phi_edge_hazard`), and it is exactly the S2 template-coercion join
    (#11554): `phi [ %v, %entry ], [ %coerced, %tmpl_coerce.slow ]`, where the
    only collecting call is on the arm that replaces `%v`.

    An edge is killed only when NO chain phi in the join block takes an
    origin-derived operand from it, so two phis that disagree about an edge
    keep it (conservative). A collector on any edge that does carry the
    value, or between the join and the bind, is still reported -- the
    `_SELFTEST_PHI_*` fixtures assert both.
    """
    tainted = {origin_reg}
    changed = True
    while changed:
        changed = False
        for r in chain:
            if r in tainted:
                continue
            d = def_of.get(r)
            if d is None or not is_transparent(d):
                continue
            if operand_regs(d.text) & tainted:
                tainted.add(r)
                changed = True
    carry = {}      # join block -> preds that carry an origin-derived operand
    replace = {}    # join block -> preds whose operand is something else
    for r in tainted:
        d = def_of.get(r)
        if d is None or not _is_phi(d):
            continue
        for val, pred in phi_incoming(d):
            val = val.strip()
            if val.startswith("%") and val[1:] in tainted:
                carry.setdefault(d.block, set()).add(pred)
            else:
                replace.setdefault(d.block, set()).add(pred)
    return frozenset((pred, blk) for blk, preds in replace.items()
                     for pred in preds - carry.get(blk, set()))


def loop_carried_blocks(f, a_blk, b_blk, barrier_blks=()):
    """Blocks on a cycle b_blk -> ... -> b_blk that enters neither a_blk nor
    any of `barrier_blks` (blocks that re-store the slot), or None when there
    is no such cycle.

    Only the unrooted-alloca mode uses this (#11590). A memory slot stored in
    `a_blk` and loaded in a loop body `b_blk` keeps its value across the
    back-edge, so a collector on that cycle is inside the window of every
    load after the first. For an SSA register `between_blocks`'s refusal to
    expand past `b_blk` is right; for a slot it misses exactly this shape.
    """
    if a_blk == b_blk:
        return None
    stop = {a_blk} | set(barrier_blks)
    if b_blk in stop:
        return None
    fwd = set()
    q = deque(s for s in f.succs[b_blk] if s in f.insns and s not in stop)
    while q:
        x = q.popleft()
        if x in fwd:
            continue
        fwd.add(x)
        if x == b_blk:
            continue
        for s in f.succs[x]:
            if s in f.insns and s not in stop:
                q.append(s)
    if b_blk not in fwd:
        return None
    bwd = set()
    q = deque(p for p in f.preds[b_blk] if p in f.insns and p not in stop)
    while q:
        x = q.popleft()
        if x in bwd:
            continue
        bwd.add(x)
        if x == b_blk:
            continue
        for p in f.preds[x]:
            if p in f.insns and p not in stop:
                q.append(p)
    return (fwd & bwd) - {b_blk}


# ---------------------------------------------------------- slot activity (must)

def must_active_slots(f):
    """Forward must-dataflow: which shadow slots are provably ACTIVE on entry
    to each block. gen = js_shadow_slot_bind(N,..), kill = js_shadow_slot_set(N,0)."""
    all_slots = set()
    for b in f.blocks:
        for ins in f.insns[b]:
            m = BIND_RE.search(ins.text)
            if m:
                all_slots.add(int(m.group(1)))
    if not all_slots:
        return {}
    entry = f.blocks[0] if f.blocks else None
    IN = {b: set(all_slots) for b in f.blocks}
    IN[entry] = set()
    changed = True
    while changed:
        changed = False
        for b in f.blocks:
            if b == entry:
                new = set()
            else:
                ps = [p for p in f.preds[b] if p in f.insns]
                if not ps:
                    new = set()
                else:
                    new = set(all_slots)
                    for p in ps:
                        new &= transfer(f, p, IN[p])
            if new != IN[b]:
                IN[b] = new
                changed = True
    return IN


def transfer(f, b, incoming):
    cur = set(incoming)
    for ins in f.insns[b]:
        m = BIND_RE.search(ins.text)
        if m:
            cur.add(int(m.group(1)))
            continue
        m = CLEAR_RE.search(ins.text)
        if m:
            cur.discard(int(m.group(1)))
    return cur


def active_at(f, IN, block, idx):
    cur = set(IN.get(block, set()))
    for ins in f.insns[block][:idx]:
        m = BIND_RE.search(ins.text)
        if m:
            cur.add(int(m.group(1)))
            continue
        m = CLEAR_RE.search(ins.text)
        if m:
            cur.discard(int(m.group(1)))
    return cur


# -------------------------------------------------------------- the check

class Violation:
    def __init__(self, module, func, alloc, store, bind, collectors, slot,
                 poll_reaching=frozenset()):
        self.module = module
        self.func = func
        self.alloc = alloc
        self.store = store
        self.bind = bind
        self.collectors = collectors
        self.slot = slot
        self.poll_reaching = poll_reaching

    @property
    def movers(self):
        return sorted({c.callee for c in self.collectors
                       if c.callee == MOVING_POLL or c.callee in self.poll_reaching
                       or c.callee in POLL_CAPABLE_RUNTIME})

    @property
    def moving(self):
        return bool(self.movers)

    @property
    def fingerprint(self):
        """Identity of this violation for allowlist matching.

        Deliberately built from names, never from SSA registers, slot indices
        or line numbers: `%12`, `slot 3` and "line 480" all move when an
        unrelated lowering above them changes by one instruction, and a
        fingerprint that churns is a fingerprint someone will replace with a
        numeric threshold. What stays put across a recompile is *which
        function*, *what it allocated*, and *what could collect before the
        root store landed* -- which is also exactly the triple a human needs
        to judge whether an entry is still the bug they signed off on.

        Coarser than one-per-instruction on purpose: two violations in the
        same function with the same alloc/collector pair collapse to one
        fingerprint, and the allowlist entry's `count` is what pins the
        multiplicity. A third one appearing later therefore still fails.
        """
        return "{}::{}::{}->{}".format(
            self.module, self.func, self.alloc.callee or "?",
            sorted({c.callee for c in self.collectors})[0]
            if self.collectors else "?",
        )


def check_func(module, f, want_moving_only=False, poll_reaching=frozenset(),
               anchor_mode="alloc"):
    if not f.blocks:
        return []
    order = {b: i for i, b in enumerate(f.blocks)}
    IN = must_active_slots(f)
    # map: alloca reg -> slot idx (from binds)
    slot_of_alloca = {}
    binds = []          # (Insn, slot, alloca)
    for b in f.blocks:
        for ins in f.insns[b]:
            m = BIND_RE.search(ins.text)
            if m:
                slot, alloca = int(m.group(1)), m.group(2)
                slot_of_alloca[alloca] = slot
                binds.append((ins, slot, alloca))

    if not binds:
        return []

    # index instructions by result register
    def_of = {}
    for b in f.blocks:
        for ins in f.insns[b]:
            if ins.result:
                def_of[ins.result] = ins

    idom = dominators(f)
    violations = []

    def window_hits(A, B, killed=frozenset()):
        """Collecting calls on some CFG path from just after A to B."""
        hits = []
        if A.block == B.block:
            for c in f.insns[A.block]:
                if _collecting_insn(c) and A.idx < c.idx < B.idx:
                    hits.append(c)
            return hits
        for c in f.insns[A.block]:
            if _collecting_insn(c) and c.idx > A.idx:
                hits.append(c)
        for c in f.insns[B.block]:
            if _collecting_insn(c) and c.idx < B.idx:
                hits.append(c)
        for m_blk in between_blocks(f, A.block, B.block, killed):
            for c in f.insns[m_blk]:
                if _collecting_insn(c):
                    hits.append(c)
        return hits

    def protected(A, B, chain, killed=frozenset()):
        """Is the value rooted some other way inside the window?  A temp-root
        push or a mutable-capture box store of any register in the value's
        provenance chain roots it (both are scanned AND rewritten)."""
        def scan(blk, lo, hi):
            for c in f.insns[blk][lo:hi]:
                if c.callee in ROOTING_CALLS and uses(c.text, chain):
                    return True
            return False
        if A.block == B.block:
            return scan(A.block, A.idx + 1, B.idx)
        if scan(A.block, A.idx + 1, len(f.insns[A.block])):
            return True
        if scan(B.block, 0, B.idx):
            return True
        for m_blk in between_blocks(f, A.block, B.block, killed):
            if scan(m_blk, 0, len(f.insns[m_blk])):
                return True
        return False

    for bind_ins, slot, alloca in binds:
        # The store this bind activates: nearest preceding store to `alloca`.
        store_ins = None
        for j in range(bind_ins.idx - 1, -1, -1):
            c = f.insns[bind_ins.block][j]
            sm = STORE_RE.match(c.text)
            if sm and sm.group(3) == alloca:
                store_ins = c
                break
        if store_ins is None:
            continue
        # Already-active slot bound to this alloca: the store itself publishes
        # the value through `bound_ptr`, so no window exists.
        if slot in active_at(f, IN, store_ins.block, store_ins.idx):
            continue
        val = STORE_RE.match(store_ins.text).group(2).strip()
        if not val.startswith("%"):
            continue
        reg = val[1:]
        chain = set()
        q = deque([reg])
        while q:
            r = q.popleft()
            if r in chain:
                continue
            chain.add(r)
            d = def_of.get(r)
            if d is not None and is_transparent(d):
                q.extend(operand_regs(d.text))
        for origin in provenance(def_of, reg):
            if anchor_mode == "alloc":
                if origin.callee is None or not ALLOC_RE.match(origin.callee):
                    continue
            else:
                # A load of a constant/global handle is not a materialization
                # worth anchoring in "any" mode either; keep calls only.
                if origin.callee is None or origin.callee in NONCOLLECTING:
                    continue
            # A branch-local birth need not dominate the merge: the phi that
            # selects it does. Follow its incoming value path (the replacing
            # edges below exclude the other arm) instead of silently dropping
            # both origins of every fast/slow allocation diamond.
            if not dominates(idom, origin.block, bind_ins.block):
                phi_dominates = any(
                    d is not None and _is_phi(d)
                    and dominates(idom, d.block, bind_ins.block)
                    and origin in provenance(def_of, d.result)
                    for d in (def_of.get(r) for r in chain))
                if not phi_dominates:
                    continue
            if origin.block == bind_ins.block and origin.idx >= bind_ins.idx:
                continue
            killed = (phi_replacing_edges(f, def_of, origin.result, chain)
                      if origin.result else frozenset())
            hits = window_hits(origin, bind_ins, killed)
            if not hits:
                continue
            if protected(origin, bind_ins, chain, killed):
                continue
            v = Violation(module, f.name, origin, store_ins, bind_ins, hits,
                          slot, poll_reaching)
            if want_moving_only and not v.moving:
                continue
            violations.append(v)
            break        # one report per bind: the widest window
    return violations


# -------------------------------------------------------------- allowlist ---
#
# Why a file of named entries and not `--max-violations N`:
#
# A numeric threshold cannot tell a new violation from an old one. Fix one bug,
# introduce a different one, and the count is unchanged and the gate is green --
# which is the failure mode this whole exercise exists to prevent. Worse, the
# number ratchets the wrong way under pressure: the cheapest way to make a red
# build green is to raise it by one, and nothing in the diff says what was
# conceded.
#
# So: one entry per known-remaining violation, each naming the issue that tracks
# it and carrying a written justification, and three properties that keep the
# file from decaying into a blanket suppression:
#
#   * an entry that matches NOTHING is an error. When the bug is fixed the entry
#     must be deleted in the same PR, so the allowlist cannot accumulate
#     tombstones that quietly widen its coverage later.
#   * an entry suppresses at most `count` violations. A second violation of the
#     same shape in the same function is new, and fails.
#   * a violation with no entry fails, regardless of how many entries exist.

ALLOWLIST_MIN_JUSTIFICATION = 40


class AllowlistError(Exception):
    """The allowlist itself is malformed, stale, or under-documented."""


class AllowEntry:
    __slots__ = ("fingerprint", "count", "issue", "justification", "matched")

    def __init__(self, fingerprint, count, issue, justification):
        self.fingerprint = fingerprint
        self.count = count
        self.issue = issue
        self.justification = justification
        self.matched = 0


def load_allowlist(path):
    """Parse and VALIDATE the allowlist. Every failure here is exit 2.

    Validation is strict because an allowlist is the one part of a gate whose
    whole purpose is to make it not fail; a typo'd field that silently parses
    to "suppress everything" would be indistinguishable from a working gate.
    """
    try:
        with open(path, "r") as fh:
            doc = json.load(fh)
    except FileNotFoundError:
        raise AllowlistError(f"{path}: no such file")
    except json.JSONDecodeError as exc:
        raise AllowlistError(f"{path}: not valid JSON: {exc}")

    if not isinstance(doc, dict) or "entries" not in doc:
        raise AllowlistError(
            f"{path}: expected a JSON object with an \"entries\" array")
    raw = doc["entries"]
    if not isinstance(raw, list):
        raise AllowlistError(f"{path}: \"entries\" must be an array")

    entries = {}
    for i, e in enumerate(raw):
        where = f"{path}: entries[{i}]"
        if not isinstance(e, dict):
            raise AllowlistError(f"{where}: must be an object")
        for field in ("fingerprint", "issue", "justification"):
            if not isinstance(e.get(field), str) or not e[field].strip():
                raise AllowlistError(
                    f"{where}: \"{field}\" is required and must be a "
                    "non-empty string")
        count = e.get("count", 1)
        if not isinstance(count, int) or isinstance(count, bool) or count < 1:
            raise AllowlistError(
                f"{where}: \"count\" must be a positive integer (got {count!r})")
        # A justification of "known issue" is not a justification. The length
        # floor is crude, but it is the difference between a reviewer having to
        # read a sentence and having to go excavate the history themselves.
        if len(e["justification"].strip()) < ALLOWLIST_MIN_JUSTIFICATION:
            raise AllowlistError(
                f"{where}: \"justification\" must be at least "
                f"{ALLOWLIST_MIN_JUSTIFICATION} characters explaining WHY this "
                "violation is known-safe or known-tracked. Suppressing a "
                "GC-rooting violation without saying why is how the next one "
                "gets waved through.")
        fp = e["fingerprint"].strip()
        if fp in entries:
            raise AllowlistError(
                f"{where}: duplicate fingerprint {fp!r}; merge the two entries "
                "and set \"count\" instead, so the suppressed multiplicity is "
                "stated in one place")
        entries[fp] = AllowEntry(fp, count, e["issue"].strip(),
                                 e["justification"].strip())
    return entries


def apply_allowlist(violations, entries):
    """Split `violations` into (suppressed, remaining) and mark entries used.

    Over-quota violations land in `remaining`: an entry is a licence for a
    stated number of hits, not for a shape.
    """
    seen = defaultdict(int)
    suppressed, remaining = [], []
    for v in violations:
        fp = v.fingerprint
        entry = entries.get(fp)
        if entry is None:
            remaining.append(v)
            continue
        seen[fp] += 1
        if seen[fp] <= entry.count:
            entry.matched += 1
            suppressed.append(v)
        else:
            remaining.append(v)
    return suppressed, remaining


def stale_entries(entries):
    """Entries that matched nothing. Always an error -- see the header note."""
    return [e for e in entries.values() if e.matched == 0]


# --------------------------------------------------- seeded-violation proof ---
#
# `--self-test` proves the checker fires on HAND-WRITTEN IR. Necessary, not
# sufficient: the fixtures are frozen text, so they keep passing even if perry's
# emitted IR drifts to a shape the parser can no longer read -- at which point
# the checker reports a serene `violations: 0` over a corpus it is not actually
# analysing. That is hazard 4 (CLAUDE.md) wearing the self-test's clothes, and
# it is the failure mode this repo has hit most often.
#
# So the gate also seeds violations into the REAL corpus and requires every one
# to be caught. For each sampled site we take a value that IS correctly rooted
# today and splice a collection point into the gap between the allocation and
# its root store -- mechanically manufacturing #7192's exact shape out of code
# that is currently right:
#
#     %v = call ptr @js_object_alloc(...)      <-- real
#     call double @js_call_function(...)       <-- spliced in
#     store ptr %v, ptr %slot                  <-- real
#     call void @js_shadow_slot_bind(...)      <-- real
#
# Only the collection point is synthetic. The function, its CFG, the allocation,
# the value's provenance chain through `or`/`bitcast`, the alloca, the store and
# the bind are all perry's own output, so the exercise covers the parser, the
# CFG builder, the provenance walk and the dominance computation against IR as
# it is actually emitted. Splicing rather than reordering also means a site
# always exists wherever a rooted allocation exists, instead of depending on the
# scheduler happening to leave a collecting call in a convenient place.
#
# If perry's IR stops having rooted allocations in the shape this matches, the
# gate goes red for "I could not seed a violation" rather than green for "I
# found none".

_ANY_BIND_RE = re.compile(
    r"^\s*call void @js_shadow_slot_bind\(i32 (\d+), ptr %([\w.$]+)\)")
_ANY_STORE_RE = re.compile(
    r"^\s*store\s+[\w\[\]x* ]+?\s+%([\w.$]+),\s*ptr %([\w.$]+)")
_ANY_ASSIGN_RE = re.compile(r"^\s*%([\w.$]+)\s*=\s*(.*)$")
_ANY_CALL_RHS_RE = re.compile(r"^call\s+[^@]*@([\w.$]+)\(")

# The spliced collection point. `js_call_function` is in POLL_CAPABLE_RUNTIME,
# so the planted violation is classified MOVING and survives `--moving-only` --
# i.e. the proof is about the configuration the gate actually ships with, not a
# laxer one. The mutant only has to be parseable by this checker, never
# compiled, so no declaration is needed.
_SEED_CALL = "  %gcseed.probe = call double @js_call_function(double 0.000000e+00)"


def _block_defs(lines, lo, hi):
    """reg -> right-hand side, for definitions in lines[lo:hi]."""
    defs = {}
    for j in range(lo, hi):
        m = _ANY_ASSIGN_RE.match(lines[j])
        if m:
            defs[m.group(1)] = m.group(2)
    return defs


def _reaches_alloc(defs, reg, limit=32):
    """Does `reg` trace back to an allocation through transparent ops only?

    Mirrors `provenance()` deliberately: the seeded site has to be one the
    checker's own anchoring would accept, otherwise a non-report is correct
    behaviour being counted as a miss.
    """
    seen = set()
    q = deque([reg])
    while q and len(seen) < limit:
        r = q.popleft()
        if r in seen:
            continue
        seen.add(r)
        rhs = defs.get(r)
        if rhs is None:
            continue
        cm = _ANY_CALL_RHS_RE.match(rhs)
        if cm:
            if ALLOC_RE.match(cm.group(1)):
                return True
            continue
        if rhs_is_transparent("%x = " + rhs):
            q.extend(re.findall(r"%([\w.$]+)", rhs))
    return False


def _seed_sites(lines):
    """Yield line indices at which to splice a collection point.

    A site is a `store`/`js_shadow_slot_bind` pair whose stored value traces
    back to an allocation earlier in the same basic block, where:

      * the slot is bound exactly once in the enclosing function and never
        `js_shadow_slot_set`, so it cannot already be active at the store --
        an already-active slot publishes through `bound_ptr` and the checker
        correctly reports nothing;
      * nothing in the gap roots the value another way, which would likewise
        make a non-report correct.

    Both exclusions matter: without them the "misses" this test reports would
    be the checker behaving properly, and the first person to see a red run
    would learn to distrust it.
    """
    fn_lo, fn_hi = 0, 0
    block_start = 0
    fn_text = ""
    for i, line in enumerate(lines):
        if line.startswith("define "):
            fn_lo = i
            fn_hi = next((k for k in range(i + 1, len(lines))
                          if lines[k].startswith("}")), len(lines))
            fn_text = "\n".join(lines[fn_lo:fn_hi])
            block_start = i + 1
            continue
        if LABEL_RE.match(line) or line.startswith("}"):
            block_start = i + 1
            continue
        if i < fn_lo or i >= fn_hi:
            continue
        bm = _ANY_BIND_RE.match(line)
        if not bm:
            continue
        slot, alloca = bm.group(1), bm.group(2)
        if i == 0:
            continue
        sm = _ANY_STORE_RE.match(lines[i - 1])
        if not sm or sm.group(2) != alloca:
            continue
        # the slot must not already be live at the store
        if fn_text.count(f"js_shadow_slot_bind(i32 {slot}, ") != 1:
            continue
        if f"js_shadow_slot_set(i32 {slot}," in fn_text:
            continue
        defs = _block_defs(lines, block_start, i - 1)
        if not _reaches_alloc(defs, sm.group(1)):
            continue
        # a rooting call already in the block would protect the mutant
        if any(rc in lines[j] for j in range(block_start, i - 1)
               for rc in ROOTING_CALLS):
            continue
        yield i - 1


def _mutate(lines, at):
    """Splice a collection point immediately above line `at`."""
    return lines[:at] + [_SEED_CALL] + lines[at:]


def seeded_violation_test(paths, moving_only, anchor, want_sites, verbose=False):
    """Return 0 if every seeded violation was caught, non-zero otherwise."""
    caught = missed = sites = 0
    misses = []
    with tempfile.TemporaryDirectory() as td:
        mutant = os.path.join(td, "mutant.ll")
        for p in sorted(paths):
            if sites >= want_sites:
                break
            with open(p, "r", errors="replace") as fh:
                lines = fh.read().splitlines()
            try:
                base, _ = _scan([p], moving_only, anchor)
            except MalformedIR:
                continue
            for at in _seed_sites(lines):
                if sites >= want_sites:
                    break
                with open(mutant, "w") as fh:
                    fh.write("\n".join(_mutate(lines, at)) + "\n")
                try:
                    after, _ = _scan([mutant], moving_only, anchor)
                except MalformedIR:
                    continue
                sites += 1
                if len(after) > len(base):
                    caught += 1
                    if verbose:
                        print(f"  seeded {os.path.basename(p)}:{at + 1} -> caught")
                else:
                    missed += 1
                    misses.append(f"{p}:{at + 1}")

    print(f"=== seeded violations: {sites} planted, {caught} caught, "
          f"{missed} MISSED")
    if sites == 0:
        print("error: could not seed a single violation into the corpus. The "
              "mutator looks for a store/bind pair whose value traces back to "
              "an allocation in the same block; finding none means perry's "
              "emitted IR no longer has the shape this checker anchors on, so "
              "a clean verdict from it would be meaningless.", file=sys.stderr)
        return 2
    if sites < want_sites:
        print(f"error: only {sites} seed site(s) found, wanted {want_sites}. "
              "Too narrow a sample to claim the checker still fires.",
              file=sys.stderr)
        return 2
    if missed:
        print("error: the checker did NOT report these seeded violations:",
              file=sys.stderr)
        for m in misses[:20]:
            print(f"  {m}", file=sys.stderr)
        print("A planted collection point between an allocation and its root "
              "store went unreported. The checker is not reading this IR the "
              "way it thinks it is; a clean verdict from it means nothing "
              "until this is explained.", file=sys.stderr)
        return 1
    return 0


# ------------------------------------------------------------- self-test ---
#
# The gate's own "can it fail?" arm. `PLANTED` is the #7186 shape: the instance
# is materialized, a call that allocates runs, and only THEN is the slot bound.
# `CLEAN` is byte-identical with the store/bind pair hoisted above the call.

_SELFTEST_PLANTED = """\
define double @perry_fn_selftest__late(double %a) {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %obj = call ptr @js_object_alloc(i32 4)
  %ret = call double @js_call_function(double %a)
  store ptr %obj, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  ret double %ret
}

define double @perry_fn_selftest__branchy(double %a, i1 %c) {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %arr = call ptr @js_array_alloc(i32 8)
  br i1 %c, label %if.then.1, label %if.merge.2

if.then.1:
  %poll = call double @js_gc_loop_safepoint(double %a)
  br label %if.merge.2

if.merge.2:
  store ptr %arr, ptr %slot
  call void @js_shadow_slot_bind(i32 1, ptr %slot)
  ret double %a
}
"""

_SELFTEST_CLEAN = """\
define double @perry_fn_selftest__early(double %a) {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %obj = call ptr @js_object_alloc(i32 4)
  store ptr %obj, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  %ret = call double @js_call_function(double %a)
  ret double %ret
}
"""

_SELFTEST_MALFORMED = """\
define double @perry_fn_selftest__nolabel(double %a) {
  %slot = alloca i64
  %obj = call ptr @js_object_alloc(i32 4)
  %ret = call double @js_call_function(double %a)
  store ptr %obj, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  ret double %ret
}
"""


# #11604: the S2 template-coercion join (#11554). `%v` is a heap value; the
# only collecting call is on the arm that REPLACES it, so on every path that
# delivers `%v` to the store nothing collects. Before #11604 this read as a
# violation (96 of them on the corpus): the window walk followed the phi back
# to `%v` and then counted the slow arm's call, a path on which the slot
# receives `%c`, not `%v`.
_SELFTEST_PHI_SAFE_EDGE = """\
define double @perry_fn_selftest__tmpl_join(double %a) {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %v = call double @js_jsvalue_to_string_method_box(double %a)
  %bits = bitcast double %v to i64
  %top = lshr i64 %bits, 48
  %is_str = icmp eq i64 %top, 32767
  br i1 %is_str, label %tmpl_coerce.merge.2, label %tmpl_coerce.slow.1

tmpl_coerce.slow.1:
  %c = call double @js_template_string_coerce_box(double %v)
  br label %tmpl_coerce.merge.2

tmpl_coerce.merge.2:
  %p = phi double [ %v, %entry.0 ], [ %c, %tmpl_coerce.slow.1 ]
  %pb = bitcast double %p to i64
  store i64 %pb, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  ret double %p
}
"""

# The two ways that join CAN still be a hazard, which the edge refinement must
# keep reporting: a collector on an edge that CARRIES `%v` into the join, and a
# collector between the join and the bind (on every path, including the one
# carrying `%v`).
_SELFTEST_PHI_HAZARD = """\
define double @perry_fn_selftest__carrying_edge(double %a, i1 %k) {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %v = call double @js_jsvalue_to_string_method_box(double %a)
  br i1 %k, label %fast.1, label %slow.2

fast.1:
  %poll = call double @js_gc_loop_safepoint(double %a)
  br label %merge.3

slow.2:
  %c = call double @js_template_string_coerce_box(double %v)
  br label %merge.3

merge.3:
  %p = phi double [ %v, %fast.1 ], [ %c, %slow.2 ]
  %pb = bitcast double %p to i64
  store i64 %pb, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  ret double %p
}

define double @perry_fn_selftest__after_join(double %a, i1 %k) {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %v = call double @js_jsvalue_to_string_method_box(double %a)
  br i1 %k, label %merge.2, label %slow.1

slow.1:
  %c = call double @js_template_string_coerce_box(double %v)
  br label %merge.2

merge.2:
  %p = phi double [ %v, %entry.0 ], [ %c, %slow.1 ]
  %ret = call double @js_call_function(double %a)
  %pb = bitcast double %p to i64
  store i64 %pb, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  ret double %ret
}
"""


# ------------------------------------------------- stale-register invariant
#
# The check above anchors on a shadow-slot BIND, so it can only see values that
# are eventually rooted. The residual #7154 offender is not one of those: the
# receiver of `inst.check(f())` is read out of a closure capture cell, kept in a
# bare register across `f()`, and never rooted at all. `--stale-registers`
# checks the more general invariant the module header states:
#
#   No register holding a GC pointer may be USED below a collection point.
#   After the last thing that can collect, every operand is either re-read from
#   a root the collector rewrote, or re-derived from immutable storage.
#
# A "heap-value source" is an instruction that yields a value which may be a GC
# pointer.  Two kinds:
#
#   * an ALLOCATION (ALLOC_RE) -- unambiguously a fresh heap object;
#   * a ROOT READ -- a load of a location the collector rewrites (a shadow-slot
#     alloca, a closure capture cell, a temp-root slot, a module global, a
#     mutable-capture box).  Reading one produces a register that is correct
#     *now* and stale after the next evacuation, which is precisely the
#     "property (2) without property (3)" failure `temp_root.rs` describes.
#
# `js_closure_get_capture_bits` is the load-bearing one and it is deliberately
# in NONCOLLECTING (closure/alloc.rs:463 is a raw slot read that cannot
# allocate) -- being non-collecting is exactly what makes it a root READ rather
# than a collection point.

# Loads of these globals are root reads: module-level variables live in
# `@perry_global_*` and are registered roots that evacuation rewrites.
GLOBAL_ROOT_RE = re.compile(r"@perry_global_[\w.$]+")

# Loads whose source is a location the collector REWRITES. A register holding
# one of these is stale below a collection point even though the value survives
# — property (2) without property (3), the module-header distinction.
#
# ## Why this lives here rather than only next to `--unrooted-allocas`
#
# It was defined twice, in effect: `--unrooted-allocas` had this pattern and
# used it, while `--stale-registers` had `GLOBAL_ROOT_RE` and knew about
# `@perry_global_*` alone. **The two modes disagreed about what a
# collector-rewritten load is, and the narrower one was wrong.**
#
# The cost of that disagreement is #7240: a string literal lowers to
# `load double, ptr @…_.str.N.handle`, and the handle global IS a registered
# root — `js_gc_register_global_root`, `codegen/string_pool.rs` — so the string
# is never swept, but an evacuating cycle REWRITES the global while a register
# loaded from it beforehand keeps the pre-move address. Measured at #7240's
# fault: the handle global held the post-move address, the register held the
# retired from-space one. `heap_source_kind` classified that load as nothing at
# all, so the register had no recognised source and no stale use could be
# attributed to it. Over #7240's own gap test the checker reported 24
# `--moving-only` stale uses at the offending call and named NEITHER of the two
# literals that actually faulted; the registry's `alerts.ts` call passes
# literals in both unprotected positions, so it reported nothing whatsoever.
#
# Unlike `js_implicit_this_set` (#7226) and `js_regexp_new` (#7227), this one
# could NOT be closed by adding a name to `ALLOC_RE` — the source is a `load`,
# not a `call`. It needs the source SET widened, which is why it waited for its
# own before/after rather than riding along with a fix.
#
# One definition, both modes, so the next reader cannot re-derive half of it.
REWRITTEN_LOAD_RE = re.compile(
    r"load\s+(?:volatile\s+)?\S+,\s*ptr\s+@(?:"
    r"(?P<strhandle>[\w.$]*_\.str\.[0-9A-Za-z]+\.handle)"   # string-literal handles
    r"|(?P<global>perry_global_[\w.$]+)"           # module-level variables
    r"|(?P<classkeys>perry_class_keys_[\w.$]+)"    # class keys (old-gen, C4b movable)
    r")"
)


# Uses that PROVE the value is a raw number, not a NaN-boxed reference.
#
# Perry represents every JS value as a NaN-boxed double, so "it is a double"
# says nothing about whether it is a pointer. But float ARITHMETIC does: a
# NaN-box carries its tag in the exponent/mantissa bits, and `fadd`-ing one
# destroys it. Codegen therefore emits these only where it has already proven
# the operand numeric — the instruction is the proof, not a heuristic about it.
#
# #7738: without this, every module-level `let n = 0` read inside a loop was
# reported as an unrooted stale register. `language/object/representation/gc-stress`'s
# `churnAcc` produced eight such hits (`taSum`, `taMix`, `churn`,
# `shapeAndI32` and their `$spec` clones), all with `fadd` as the "stale use".
# A stale NUMBER is just a number; there is nothing for the collector to
# rewrite and nothing to dereference.
#
# Deliberately per-USE, not per-source. A register with one arithmetic use and
# one dereference is still reported for the dereference — which is the case
# that matters, and which a source-level filter would have silently dropped.
# `fcmp` needs care and gets exactly the ORDERED predicates. An ordered
# comparison (`oeq ogt oge olt ole one ord`) is false unless BOTH operands are
# non-NaN — and every NaN-boxed reference is, by construction, a NaN. So an
# ordered predicate on a boxed pointer is a constant `false`, which codegen has
# no reason to emit; seeing one is proof the operand is a real number.
#
# The UNORDERED predicates (`une uno ueq ugt uge ult ule`) are excluded on
# purpose: `fcmp uno` is exactly how a NaN-box tag check is written, so treating
# it as numeric proof would blind the checker to the pointer case it exists for.
NUMERIC_PROOF_USE_RE = re.compile(
    r"=\s*(?:fadd|fsub|fmul|fdiv|frem"
    r"|fcmp\s+(?:fast\s+|nnan\s+|ninf\s+|nsz\s+|arcp\s+|contract\s+|afn\s+|reassoc\s+)*"
    r"(?:oeq|ogt|oge|olt|ole|one|ord)\s"
    r")"
)


def use_proves_numeric(text):
    """Does this instruction prove its operands are raw numbers?"""
    return NUMERIC_PROOF_USE_RE.search(text) is not None


# A module-level definition whose kind keyword is `constant`, not `global`:
#   @m_.str.7.handle = internal unnamed_addr externally_initialized constant double ...
# Linkage, visibility, `unnamed_addr`, `thread_local(..)`, `addrspace(N)` and
# `externally_initialized` may precede the keyword; only words are allowed
# there, so a `global` definition whose initializer mentions `constant` (a
# constant expression) cannot match.
CONSTANT_GLOBAL_DEF_RE = re.compile(
    r'^@(?:"([^"]*)"|([-\w.$]+))\s*=\s*'
    r'(?:[a-z_]+(?:\([^)]*\))?\s+)*constant\s'
)
_LOAD_GLOBAL_RE = re.compile(
    r"=\s*load\s+(?:atomic\s+)?(?:volatile\s+)?[^,]+,\s*ptr\s+@([-\w.$]+)")


def loads_constant_global(text, constant_globals):
    """Is this a load whose pointer operand IS a global defined `constant`?

    Such a location is never written after program start (a store to it is
    undefined behaviour, and the program is mapped read-only), so the
    collector does not rewrite it and a register loaded from it equals every
    later load of it. Whatever object it names, the register cannot go stale
    relative to the global: if that object could move, the global itself would
    be stale. This is what makes executable string images
    (`codegen/string_pool.rs`, `image.rs`: `.str.N.handle = ... constant double
    <image pointer | STRING_TAG>`) a non-source. A `global` handle (dylib /
    staticlib, Mach-O runtime-boxed images, agent TLS strings) keeps the
    #7240 classification.
    """
    if not constant_globals:
        return False
    m = _LOAD_GLOBAL_RE.search(text)
    return bool(m) and m.group(1) in constant_globals


def rewritten_load_kind(text):
    """Which collector-rewritten global does this load read, if any?

    Returns the source kind (`strhandle` / `global` / `classkeys`) so the
    `--stale-registers` breakdown can be triaged one population at a time —
    they have genuinely different verdicts, and lumping them under one label
    would hide that.
    """
    m = REWRITTEN_LOAD_RE.search(text)
    return None if m is None else m.lastgroup

# Calls that READ a collector-rewritten location into a register.
ROOT_READ_CALLS = {
    "js_closure_get_capture_bits",   # closure/alloc.rs:463 capture cell read
    "js_closure_get_capture_ptr",
    "js_gc_temp_root_get",           # a MUTABLE root: rewritten on evacuation
    "js_box_get_bits",               # box.rs mutable-capture cell read
    "js_new_target_get",
    # A non-collecting SETTER of a scanned mutable cell that returns the
    # previous value is a root READ too (#7214 left `prev_this` unrooted for a
    # whole PR because the implicit-`this` swap was not listed here): being
    # non-collecting is what makes a call a root read. `js_new_target_set`
    # returns its previous value too; it must be listed here if generated
    # code ever uses that result (`new_target_save` reads the cell with
    # `js_new_target_get` first instead).
    # `js_get_string_pointer_unified` is a candidate and is deliberately left
    # out for now: its result IS a raw heap address in a bare register, but it
    # is not in NONCOLLECTING (its SSO branch allocates), so classifying it as
    # a source would report the whole `unbox_str_handle` family in one go --
    # roughly forty sites across lower_string_method.rs alone. That is a real
    # population and it needs its own measured count and its own triage rather
    # than being folded into this change. #7213.
}

# Argument positions that make a stale pointer FATAL rather than merely wrong:
# the value is dereferenced as an object.  Used only for ranking, never to
# suppress -- the check stays one-sided.
RECEIVER_SINKS = re.compile(
    r"^js_("
    r"typed_feedback_native_call_method\w*|native_call_method\w*|"
    r"native_call_value|object_get_field\w*|object_set_field\w*|"
    r"object_get_property|object_set_property|put_value_set_dyn_ic|"
    r"get_value_dyn_ic|closure_call\w*|call_closure|call_function|"
    r"call_value|invoke_closure|apply_function|"
    r"array_\w+|map_\w+|set_\w+|typed_feedback_\w*call\w*|"
    # A stale RegExpHeader* is dereferenced immediately by both of these —
    # this is #7154's residual, and it faulted rather than merely answering
    # wrong, so it belongs in the fatal ranking and not just the raw count.
    r"regexp_test|regexp_exec|regexp_match\w*|regexp_replace\w*|"
    # Both read the function's closure header (`is_callable_function_value`)
    # to key its synthetic class id. A stale function register here faulted
    # at moment's module init (#11635), so it ranks as fatal too.
    r"register_function_prototype_method|get_function_prototype_method"
    r")$"
)


def heap_source_kind(ins, slot_of_alloca, constant_globals=frozenset()):
    """Classify `ins` as a producer of a possibly-GC-pointer register."""
    if ins.result is None:
        return None
    if ins.callee is not None:
        if ALLOC_RE.match(ins.callee):
            return "alloc"
        if ins.callee in ROOT_READ_CALLS:
            return "capture" if "capture" in ins.callee else "rootread"
        return None
    if "= load " in ins.text:
        # `GLOBAL_ROOT_RE` first, and deliberately: it is the looser of the two
        # (it matches the name anywhere in the line, so it still catches a load
        # through a `getelementptr` on the global) and it keeps the `global`
        # population reporting under exactly the label it reported under
        # before. This widening is then strictly ADDITIVE — no previously
        # reported source changes kind, only sources that were invisible start
        # appearing — which is the property the gate's baselined counts need.
        if loads_constant_global(ins.text, constant_globals):
            return None
        if GLOBAL_ROOT_RE.search(ins.text):
            return "global"
        # #7240's third follow-up: a load of a string-literal handle global is
        # a heap-value source. See `REWRITTEN_LOAD_RE`.
        kind = rewritten_load_kind(ins.text)
        if kind is not None:
            return kind
        m = re.search(r"load\s+(?:volatile\s+)?(?:i64|double)\s*,\s*ptr %([\w.$]+)", ins.text)
        if m and m.group(1) in slot_of_alloca:
            return "slotload"
    return None


class StaleUse:
    def __init__(self, module, func, src, kind, use, collectors, reg,
                 poll_reaching=frozenset()):
        self.module = module
        self.func = func
        self.src = src
        self.kind = kind
        self.use = use
        self.collectors = collectors
        self.reg = reg
        self.poll_reaching = poll_reaching

    @property
    def movers(self):
        return sorted({c.callee for c in self.collectors
                       if c.callee == MOVING_POLL or c.callee in self.poll_reaching
                       or c.callee in POLL_CAPABLE_RUNTIME})

    @property
    def moving(self):
        return bool(self.movers)

    @property
    def fatal_sink(self):
        return bool(self.use.callee and RECEIVER_SINKS.match(self.use.callee))


def check_func_stale(module, f, poll_reaching=frozenset(), moving_only=False):
    """Report registers holding a heap value that are USED below a collection
    point without being re-read from a root."""
    if not f.blocks:
        return []
    slot_of_alloca = {}
    for b in f.blocks:
        for ins in f.insns[b]:
            m = BIND_RE.search(ins.text)
            if m:
                slot_of_alloca[m.group(2)] = int(m.group(1))

    def_of = {}
    for b in f.blocks:
        for ins in f.insns[b]:
            if ins.result:
                def_of[ins.result] = ins

    idom = dominators(f)
    out = []

    for b in f.blocks:
        for src in f.insns[b]:
            kind = heap_source_kind(src, slot_of_alloca, f.constant_globals)
            if kind is None:
                continue
            # Forward closure over bit-level/identity ops: the untagged
            # pointer, the nanbox and the bitcast are all the same address.
            chain = {src.result}
            grew = True
            while grew:
                grew = False
                for bb in f.blocks:
                    for ins in f.insns[bb]:
                        if (ins.result and ins.result not in chain
                                and is_transparent(ins)
                                and uses(ins.text, chain)):
                            chain.add(ins.result)
                            grew = True
            direct = None   # phi-free closure, built on first need (#11604)
            # First real (non-transparent) use of any register in the chain
            # that sits below a collection point.
            for bb in f.blocks:
                if not dominates(idom, src.block, bb):
                    continue
                for use in f.insns[bb]:
                    if use.result in chain or is_transparent(use):
                        continue
                    if not uses(use.text, chain):
                        continue
                    if use.block == src.block and use.idx <= src.idx:
                        continue
                    # `js_shadow_slot_bind(N, ptr %alloca)` names the alloca,
                    # not the value; a store THROUGH the chain is a use of the
                    # pointer operand only when the chain is the stored value.
                    hits = window_hits_generic(f, src, use)
                    if not hits:
                        continue
                    # #11604: a use reached only through a phi edge that
                    # REPLACES the source is not below that edge's collector.
                    # Refining can only remove hits, so it runs only when
                    # there are some.
                    if direct is None:
                        direct = _phi_free_closure(def_of, src.result, chain)
                    killed = _stale_use_replacing_edges(
                        f, def_of, src.result, chain, direct, use)
                    if killed:
                        hits = window_hits_generic(f, src, use, killed=killed)
                        if not hits:
                            continue
                    v = StaleUse(module, f.name, src, kind, use, hits,
                                 src.result, poll_reaching)
                    if moving_only and not v.moving:
                        continue
                    out.append(v)
                    break
                else:
                    continue
                break
    return out


def _phi_free_closure(def_of, src_reg, chain):
    """The registers of `chain` (the source's forward transparent closure)
    that derive from `src_reg` WITHOUT passing through a phi: they carry the
    source on every path."""
    direct = {src_reg}
    grew = True
    while grew:
        grew = False
        for r in chain:
            if r in direct:
                continue
            d = def_of.get(r)
            if (d is not None and not _is_phi(d) and is_transparent(d)
                    and operand_regs(d.text) & direct):
                direct.add(r)
                grew = True
    return direct


def _stale_use_replacing_edges(f, def_of, src_reg, chain, direct, use):
    """`phi_replacing_edges` for a stale-register use (#11604).

    The use reads the source only through a phi when none of the chain
    registers it names is in `direct` (the phi-free closure). Then a path
    that enters such a phi through an edge carrying something else delivers
    that other value to the use, and a collector reachable only through that
    edge is not in the source's window. S2's template join is the case:
    `phi [ %v, %entry ], [ %coerced, %tmpl_coerce.slow ]` then a store of
    the phi, where the only collector is the slow arm's call. If the use
    names any directly-derived register, nothing is dropped.
    """
    used = {r for r in operand_regs(use.text) if r in chain}
    if not used or used & direct:
        return frozenset()
    back = set()
    q = deque(used)
    while q:
        r = q.popleft()
        if r in back:
            continue
        back.add(r)
        d = def_of.get(r)
        if d is not None and is_transparent(d):
            q.extend(operand_regs(d.text))
    return phi_replacing_edges(f, def_of, src_reg, back)


def _collecting_insn(ins):
    # The fast birth call shares a symbol with the collecting slow call.
    # Codegen proves the fast arm leaf at the call site, never on the symbol.
    if ins.callee in {"perry_birth_class", "perry_birth_empty_array",
                      "perry_birth_empty_array_16", "perry_birth_empty_array_n"}:
        if '"gc-leaf-function"' in ins.text:
            return False
    return is_collecting(ins.callee)


def window_hits_generic(f, A, B, pred=_collecting_insn, killed=frozenset()):
    """Collection points on some CFG path from just after A to just before B.

    `pred` decides what a collection point IS. The shadow modes pass the
    default, which asks `is_collecting(callee)` and therefore depends on
    `NONCOLLECTING` being right. The statepoint mode passes `_is_statepoint`,
    where the judgement was already made by LLVM and is in the IR.
    """
    hits = []
    if A.block == B.block:
        for c in f.insns[A.block]:
            if pred(c) and A.idx < c.idx < B.idx:
                hits.append(c)
        return hits
    for c in f.insns[A.block]:
        if pred(c) and c.idx > A.idx:
            hits.append(c)
    for c in f.insns[B.block]:
        if pred(c) and c.idx < B.idx:
            hits.append(c)
    for m_blk in between_blocks(f, A.block, B.block, killed):
        for c in f.insns[m_blk]:
            if pred(c):
                hits.append(c)
    return hits


def run_stale(parsed, poll_reaching, verbose, moving_only, fatal_only,
              max_stale=None):
    total = 0
    per_kind = defaultdict(int)
    per_sink = defaultdict(int)
    out = []
    for mod, fs in parsed:
        for f in fs:
            for v in check_func_stale(mod, f, poll_reaching, moving_only):
                if fatal_only and not v.fatal_sink:
                    continue
                total += 1
                per_kind[v.kind] += 1
                per_sink[v.use.callee or "store"] += 1
                cs = sorted({c.callee for c in v.collectors})
                out.append(
                    f"{mod}::{f.name}\n"
                    f"  source ({v.kind}): {v.src.text.strip()}\n"
                    f"  stale use       : {v.use.text.strip()}\n"
                    f"  between         : {', '.join(cs[:6])}"
                    f"{'  (+%d more)' % (len(cs) - 6) if len(cs) > 6 else ''}\n"
                    f"  MOVING          : "
                    f"{('YES via ' + ', '.join(v.movers[:3])) if v.moving else 'no'}\n"
                )
    if verbose:
        print("\n".join(out))
    print(f"=== stale-register uses: {total}")
    for k, n in sorted(per_kind.items(), key=lambda kv: -kv[1]):
        print(f"  {n:6d}  source={k}")
    for k, n in sorted(per_sink.items(), key=lambda kv: -kv[1])[:15]:
        print(f"  {n:6d}  sink={k}")

    # This mode is a DIAGNOSTIC, and unlike the bind-anchored check it is not
    # calibrated to zero. The count is dominated by values the checker cannot
    # prove are pointers, and even the `--fatal-sinks` slice still carries a
    # known-unfixed class (`js_closure_call*`, #7154), so `!= 0` is the normal
    # state of a healthy tree. Exiting 1 on any hit would make this a check
    # that can never pass, which is the same failure as the four "a gate that
    # cannot fail" hazards in CLAUDE.md read backwards: every caller learns to
    # ignore the exit status, and the day it means something nobody is looking.
    # Ranked leads are the product. Gating is opt-in and explicit via
    # --max-stale, which is how a calibrated slice becomes a ratchet later.
    if max_stale is not None:
        if total > max_stale:
            print(f"error: {total} stale-register use(s), budget is "
                  f"{max_stale}. Lower the count or raise --max-stale "
                  "deliberately.", file=sys.stderr)
            return 1
        print(f"within budget: {total} <= {max_stale}")
    return 0



# ------------------------------------------------- unrooted-alloca check ---
#
# The third way the invariant breaks (#7202), and the one the bind-anchored
# check above is structurally blind to.
#
# #7184 was a root store whose slot index fell outside the pushed frame.
# #7192 was a root store emitted after a collection point. Both produce a
# `js_shadow_slot_bind` for the checker to anchor on. This one produces NONE:
# the value lives in a plain `alloca_entry` for its whole lifetime, so the
# collector neither marks nor rewrites it, and a scan that starts from binds
# reports the function clean while every load below the collection point names
# from-space.
#
# The shape, from `lower_call/new.rs`'s inline-constructor `this` slot:
#
#     %slot = alloca double                    ; never in a js_shadow_slot_bind
#     store double %inst, ptr %slot
#     %x  = call double @user_fn()             ; collects; the instance MOVES
#     %t  = load double, ptr %slot             ; from-space
#
# It reports an alloca when ALL of:
#   1. it is never an operand of `js_shadow_slot_bind` anywhere in the function
#      (a bind makes the collector rewrite it, which is the fix);
#   2. some store into it carries a value whose provenance is a heap-value
#      source that can MOVE or be RECLAIMED — an allocation, or a load of a
#      collector-rewritten location, minus the exemptions enumerated in
#      `IMMOVABLE_SOURCES` (#7210: being a location the collector rewrites is
#      not the same as naming an object that can move);
#   3. a collecting call sits on some CFG path between that store and a LOAD of
#      the alloca.
#
# One-sided in the same direction as the bind-anchored check: `NONCOLLECTING`
# is the only place a call is declared safe, so a missing entry costs a false
# positive and never a missed bug. It is reported separately from the
# bind-anchored count because its two populations are disjoint by construction.

# `REWRITTEN_LOAD_RE` — the loads whose source the collector rewrites — is
# defined once, up with `GLOBAL_ROOT_RE` and the rest of the heap-value source
# vocabulary, because `--stale-registers` needs the same answer this mode does.
# It used to live only here, and the two modes disagreeing about it is exactly
# what made #7240's string-literal argument invisible; see the comment there.

# Calls that MATERIALIZE a heap value (a superset of ALLOC_RE: anything that
# hands back an object the collector can move).
HEAP_SOURCE_CALLS = frozenset({
    "js_gc_temp_root_get", "js_shadow_slot_get", "js_closure_get_capture_bits",
    "js_box_get_bits", "js_new_target_get",
    "js_static_this_resolve", "js_get_exception",
    # A catch entry's try-end + get + clear in one call: hands back the
    # exception exactly as js_get_exception does.
    "js_catch_enter",
})


# ------------------------------------------------- movability vs rewritability
#
# #7210 measured this predicate and found ALL 66 of its `--moving-only` hits to
# be false positives, for one reason: it answered
#
#     "does the collector REWRITE this location?"
#
# when the question the report is about is
#
#     "can the OBJECT this register names go bad while it sits in unrooted
#      memory across a collection?"
#
# Those are different questions, and `@perry_class_keys_*` is exactly where
# they come apart. The GLOBAL is registered with `js_gc_register_global_root`
# (`perry-codegen/src/codegen/string_pool.rs:477`) — so yes, the collector
# rewrites it. But the ARRAY it names is allocated by
# `js_build_class_keys_array` through `js_array_alloc_with_length_longlived`
# (`perry-runtime/src/object/alloc.rs:320,337`), i.e. in the OLD arena, which
# the nursery copying minor never relocates. 64 of the 66 were that, and 2 were
# `js_box_alloc_bits`, which formerly allocated outside the GC heap. Both
# exemptions have since been removed: class-key arrays and boxes can move.
#
# A register naming an object can go bad in exactly two independent ways, and
# the exemptions below have to close BOTH or they are unsound:
#
#   MOVABLE      some shipped/tested collector configuration relocates the
#                object, so the held address becomes stale. Only this one is
#                what `--moving-only` is about.
#   RECLAIMABLE  the object is freed if nothing else keeps it reachable, so
#                holding it in storage the precise root walk never visits is a
#                premature sweep (#7230's staging-buffer defect). This is what
#                the default (non-`--moving-only`) mode additionally covers.
#
# An exemption asserts BOTH are false and says why. It is one-sided in the
# UNSAFE direction — a source not listed here keeps the old, conservative
# classification — so the cost of forgetting one is a false positive, never a
# missed bug.
#
# ★ Every premise below is machine-checked by `--audit-immovable-sources`
# (wired into the gc-root-dominance workflow), and every exemption has a CLI
# knob that turns it back OFF so the counterfactual is one flag away rather
# than tribal knowledge. Both are deliberate: an exemption justified only by a
# comment is the shape that rots, and #7210's two conditions were written down
# precisely so somebody could re-check them.

class ImmovableSource:
    """A heap-value source whose object can neither move nor be reclaimed.

    `probes` are (path, regex, must_match) triples over the repository. They
    are the PREMISES of the exemption, not decoration: if one stops holding,
    `--audit-immovable-sources` goes red and the exemption must be re-argued
    rather than silently continuing to suppress real hazards.
    """

    def __init__(self, key, label, knob, callees=frozenset(), load_re=None,
                 not_movable_because="", not_reclaimable_because="",
                 becomes_real_when="", probes=()):
        self.key = key
        self.label = label
        self.knob = knob
        self.callees = frozenset(callees)
        self.load_re = load_re
        self.not_movable_because = not_movable_because
        self.not_reclaimable_because = not_reclaimable_because
        self.becomes_real_when = becomes_real_when
        self.probes = tuple(probes)

    def matches(self, ins):
        if ins.callee is not None:
            return ins.callee in self.callees
        return bool(self.load_re and self.load_re.search(ins.text))


# rustfmt puts a top-level fn's closing brace at column 0, so "from the
# signature to the next line that is exactly `}`" is the body and nothing else.
def rust_fn_body(path, fn_name):
    """Source text of a top-level Rust fn, or None if it is not there."""
    try:
        with open(path, encoding="utf-8", errors="replace") as fh:
            lines = fh.read().splitlines()
    except OSError:
        return None
    start = None
    for i, line in enumerate(lines):
        if re.search(r"\bfn\s+" + re.escape(fn_name) + r"\b", line):
            start = i
            break
    if start is None:
        return None
    for j in range(start + 1, len(lines)):
        if lines[j] == "}":
            return "\n".join(lines[start:j + 1])
    return None


IMMOVABLE_SOURCES = ()


def audit_immovable_sources():
    """Exit status for `--audit-immovable-sources`. 0 clean, 2 on a stale premise.

    Every `IMMOVABLE_SOURCES` entry SUPPRESSES reports. An exemption whose
    premise has quietly stopped holding is strictly worse than no exemption:
    it reads as a triaged false positive and is a live hazard. So the premises
    are a gate rather than a paragraph.
    """
    if not os.path.isdir("crates/perry-runtime/src"):
        print("error: run --audit-immovable-sources from the repository root "
              "(crates/perry-runtime/src not found).", file=sys.stderr)
        return 2
    if not IMMOVABLE_SOURCES:
        print("=== no immovable-source exemptions; boxes are GC objects")
        return 0
    bad = 0
    n_probes = 0
    for src in IMMOVABLE_SOURCES:
        print(f"=== {src.key}: {src.label}")
        if not src.probes:
            print("  error: exemption has no probes — its premise is "
                  "unverifiable", file=sys.stderr)
            bad += 1
            continue
        for name, fn in src.probes:
            n_probes += 1
            ok, detail = fn()
            print(f"  [{'ok ' if ok else 'FAIL'}] {name}: {detail}")
            if not ok:
                bad += 1
    print(f"=== immovable-source premises: {n_probes} probe(s), {bad} failing")
    if bad:
        print("error: an exemption's premise no longer holds. The reports it "
              "was suppressing are real again — re-run with the exemption's "
              "knob (see --help) to see them.", file=sys.stderr)
        return 2
    return 0


def classify_heap_source(ins, exempt=True, assume_boxes_in_gc_heap=False):
    """`(is_heap_source, is_hazardous, exemption_or_None)` for one instruction.

    `is_hazardous` is the reportable property: the object can move, or can be
    reclaimed, while held in storage the precise root walk never visits. A
    source that is neither is a heap value the checker recognises and
    deliberately does not report.
    """
    if ins.callee is not None:
        is_source = bool(ALLOC_RE.match(ins.callee)) or ins.callee in HEAP_SOURCE_CALLS
    else:
        is_source = bool(REWRITTEN_LOAD_RE.search(ins.text))
    if not is_source:
        return (False, False, None)
    if not exempt:
        return (True, True, None)
    assumed = {"assume_boxes_in_gc_heap": assume_boxes_in_gc_heap}
    for src in IMMOVABLE_SOURCES:
        if src.matches(ins):
            if assumed.get(src.knob):
                return (True, True, None)
            return (True, False, src)
    return (True, True, None)


ARRAY_VALUE_HELPERS = {
    # These return a JS value in an f64-sized box. The numeric fast-path
    # helper is outside this change's recognition scope.
    "js_array_get_element", "js_array_get_element_f64",
    "js_array_get_f64", "js_array_get_f64_unchecked",
}


def _array_element_loads(f, def_of):
    """Find inline array payload loads without treating arbitrary loads as JS values.

    The current fast path validates an ArrayHeader by loading its type word
    from `base - 8`, masking the type/flags, and comparing with the array kind
    (1). It then loads an i64 payload through address arithmetic rooted at
    that same masked base. Requiring both shapes avoids classifying counters,
    ordinary object fields, or numeric arithmetic as heap values.
    """
    defs = def_of

    array_bases = set()
    for b in f.blocks:
        for ins in f.insns[b]:
            # %tag = and i32 %header, 67141887
            # %is_array = icmp eq i32 %tag, 1
            cmp = re.search(r"icmp\s+eq\s+i32\s+%([\w.$]+),\s*1\b", ins.text)
            if not cmp:
                continue
            tag = defs.get(cmp.group(1))
            if tag is None or not re.search(
                    r"=\s*and\s+i32\s+%[\w.$]+,\s*67141887\b", tag.text):
                continue
            header_load = defs.get(next(iter(operand_regs(tag.text)), ""))
            if header_load is None or "= load i32," not in header_load.text:
                continue
            header_ptr = next(iter(operand_regs(header_load.text)), "")
            inttoptr = defs.get(header_ptr)
            if inttoptr is None or "= inttoptr i64" not in inttoptr.text:
                continue
            sub = defs.get(next(iter(operand_regs(inttoptr.text)), ""))
            if sub is None or not re.search(
                    r"=\s*sub\s+i64\s+%([\w.$]+),\s*8\b", sub.text):
                continue
            base = sub.text.split("=", 1)[1]
            base_reg = re.search(r"%([\w.$]+)", base)
            if not base_reg:
                continue
            masked = defs.get(base_reg.group(1))
            if masked is not None and re.search(
                    r"=\s*and\s+i64\s+%[\w.$]+,\s*281474976710655\b", masked.text):
                array_bases.add(base_reg.group(1))

    loads = set()
    if not array_bases:
        return loads
    for b in f.blocks:
        for ins in f.insns[b]:
            if "= load i64," not in ins.text:
                continue
            ptr = LOAD_FROM_RE.search(ins.text)
            if ptr is None:
                continue
            inttoptr = defs.get(ptr.group(1))
            if inttoptr is None or "= inttoptr i64" not in inttoptr.text:
                continue
            address = defs.get(next(iter(operand_regs(inttoptr.text)), ""))
            if address is None or not re.search(
                    r"=\s*add\s+i64\s+%([\w.$]+),\s*%([\w.$]+)",
                    address.text):
                continue
            lhs, rhs = re.search(
                r"=\s*add\s+i64\s+%([\w.$]+),\s*%([\w.$]+)",
                address.text).groups()
            base_side, offset_side = defs.get(lhs), defs.get(rhs)
            if base_side is None or offset_side is None:
                continue
            base_match = re.search(r"=\s*sub\s+i64\s+%([\w.$]+),\s*8\b",
                                   base_side.text)
            if not base_match or base_match.group(1) not in array_bases:
                continue
            if not re.search(r"=\s*shl\s+i64\s+%[\w.$]+,\s*3\b",
                             offset_side.text):
                continue
            loads.add(ins.result)
    return loads


def heap_value_origins(def_of, reg, slot_load_sources, local_slots,
                       array_loads):
    """Follow boxed heap values through SSA copies and local stack slots.

    Local slot loads use their reaching stores, computed by a monotone CFG
    fixed point. This handles loops/cycles without a recursion cutoff;
    constant-only slots still have no heap origin. Rooting remains attached
    to each destination alloca in `check_func_unrooted_allocas`.
    """
    origins = []
    seen = set()
    work = [reg]
    while work:
        current = work.pop()
        if current in seen:
            continue
        seen.add(current)
        ins = def_of.get(current)
        if ins is None:
            continue
        if current in array_loads:
            origins.append(ins)
            continue
        if is_transparent(ins):
            work.extend(operand_regs(ins.text))
            continue
        if "= load " in ins.text:
            slot = LOAD_FROM_RE.search(ins.text)
            if slot and slot.group(1) in local_slots:
                work.extend(slot_load_sources.get(current, ()))
                continue
        if ins.callee in ARRAY_VALUE_HELPERS:
            origins.append(ins)
        elif ins.callee is not None or "= load " in ins.text:
            origins.append(ins)
    return origins

ALLOCA_RE = re.compile(r"^\s*%([\w.$]+)\s*=\s*alloca\s+(.+)$")
LOAD_FROM_RE = re.compile(r"=\s*load\s+[^,]+,\s*ptr\s+%([\w.$]+)")
# Types that can hold a NaN-boxed JS value or a raw heap address. An `i32`/`i1`
# slot is a counter or a flag and cannot name the heap.
GC_CAPABLE_ALLOCA_TYPES = ("double", "i64", "[")


class UnrootedAlloca:
    def __init__(self, module, func, alloca, store, load, collectors,
                 poll_reaching=frozenset()):
        self.module = module
        self.func = func
        self.alloca = alloca
        self.store = store
        self.load = load
        self.collectors = collectors
        self.poll_reaching = poll_reaching

    @property
    def movers(self):
        return sorted({c.callee for c in self.collectors
                       if c.callee == MOVING_POLL or c.callee in self.poll_reaching
                       or c.callee in POLL_CAPABLE_RUNTIME})

    @property
    def moving(self):
        return bool(self.movers)


def _is_heap_source(ins, **kw):
    """Does `ins` materialize a value that can go bad in unrooted storage?

    Not "is this a heap value" and not "does the collector rewrite this
    location" — see the EXEMPTIONS block above for why conflating those cost
    #7210 sixty-six false positives.
    """
    _src, hazardous, _why = classify_heap_source(ins, **kw)
    return hazardous


# ## Flag correlation: a refresh guarded by the same flag as the use
#
# A loop region keeps an unrooted DERIVED address (an array's element base) in
# an `i64` alloca and re-derives it from the root at the loop poll -- but only
# while the region is valid:
#
#     gcpoll:   call @js_gc_loop_safepoint()
#               %v = load i1, ptr %valid
#               br i1 %v, label %refresh, label %done   ; refresh stores %base
#     body:     %v2 = load i1, ptr %valid
#               br i1 %v2, label %fast, label %slow     ; only %fast loads %base
#
# The store->collect->load window sees the poll between the preheader store
# and the fast load and reports it: it cannot tell that every path that skips
# the refresh has `%valid` false, and that every path to the load has `%valid`
# true. The two conditions are the same memory cell, read twice.
#
# `flag_path_feasible` asks the window's question again, path by path, while
# tracking the value of every `i1` alloca that only this function can write
# (its address reaches nothing but the pointer operand of a direct `load i1` /
# `store i1`, so no call and no other pointer can change it). A conditional
# branch on a register loaded from such a cell follows only the edge consistent
# with the cell's value on that path; `and`/`or`/`xor` of such values (and of
# constants) are evaluated when their result is determined. Everything else --
# a `phi`, a comparison, an undetermined `and` -- follows both edges, and a
# register forgets its value
# whenever its defining instruction runs again, so the search only ever drops
# a path that CANNOT execute. It answers:
#
#   True   some flag-consistent path runs store -> collecting call -> load with
#          no other store of the slot between: the window's report stands;
#   False  no such path exists: the report is discharged, and TALLIED, never
#          silent (a zero next to "discharged: 40" is a different corpus from a
#          zero next to "discharged: 0");
#   None   the search exceeded its budget: treated as True (fail closed).
#
# It never discharges anything the plain window would not have reported, and
# it needs the refreshing store to be ON every collecting path to the load: a
# refresh that is skipped, guarded by a different cell, or guarded by a cell
# whose address escapes leaves the report standing. The self-test plants each.
FLAG_SEARCH_BUDGET = 400_000
_FLAG_LOAD_RE = re.compile(
    r"^\s*%([\w.$]+)\s*=\s*load\s+(?:volatile\s+)?i1,\s*ptr\s+%([\w.$]+)\s*(?:,.*)?$")
_FLAG_STORE_RE = re.compile(
    r"^\s*store\s+(?:volatile\s+)?i1\s+([^,]+),\s*ptr\s+%([\w.$]+)\s*(?:,.*)?$")
_I1_LOGIC_RE = re.compile(
    r"^\s*%[\w.$]+\s*=\s*(and|or|xor)\s+i1\s+([^,\s]+),\s*([^,\s]+)\s*$")


def _eval_i1(op, a, b, env):
    """`and`/`or`/`xor` on i1 operands that are constants or registers with a
    known value on this path; None when the result is not determined."""
    def val(x):
        if x in ("true", "1"):
            return 1
        if x in ("false", "0"):
            return 0
        if x.startswith("%"):
            return env.get(x[1:])
        return None
    va, vb = val(a), val(b)
    if op == "and":
        if va == 0 or vb == 0:
            return 0
        return 1 if (va, vb) == (1, 1) else None
    if op == "or":
        if va == 1 or vb == 1:
            return 1
        return 0 if (va, vb) == (0, 0) else None
    if va is None or vb is None:
        return None
    return va ^ vb


_BR_COND_REG_RE = re.compile(
    rf"^\s*br i1 %([\w.$]+), label %({LLVM_LABEL_TOKEN}), "
    rf"label %({LLVM_LABEL_TOKEN})")


def local_flag_cells(f):
    """`i1` allocas whose address is used ONLY as the pointer of a direct
    `load i1` / `store i1` in `f`: cells no call and no other pointer can
    write."""
    cells = set()
    for b in f.blocks:
        for ins in f.insns[b]:
            am = ALLOCA_RE.match(ins.text)
            if am and am.group(2).split(",")[0].strip() == "i1":
                cells.add(am.group(1))
    if not cells:
        return cells
    for b in f.blocks:
        for ins in f.insns[b]:
            if ALLOCA_RE.match(ins.text):
                continue
            regs = set(operand_regs(ins.text)) & cells
            if not regs:
                continue
            ok = set()
            lm = _FLAG_LOAD_RE.match(ins.text)
            if lm:
                ok.add(lm.group(2))
            sm = _FLAG_STORE_RE.match(ins.text)
            if sm and sm.group(1).strip().lstrip("%") not in cells:
                ok.add(sm.group(2))
            cells -= regs - ok
    return cells


def flag_path_feasible(f, st, ld, reg, cells, is_mover,
                       budget=None):
    """Is there a flag-consistent path `st` -> collecting call -> `ld` with no
    other store of `reg` between? Returns `(answer, level)`: answer True /
    False / None (budget exceeded), level 2 if such a path's collection can be
    a moving one, else 1."""
    store_re = re.compile(
        r"^\s*store\s+[^,]+,\s*ptr\s+%" + re.escape(reg) + r"\s*(?:,.*)?$")
    if budget is None:
        budget = FLAG_SEARCH_BUDGET
    best = 0
    seen = set()
    work = [(st.block, st.idx + 1, 0, (), ())]
    steps = 0
    while work:
        item = work.pop()
        if item in seen:
            continue
        seen.add(item)
        steps += 1
        if steps > budget:
            return None, 2
        blk, start, stale, slots_t, env_t = item
        states = [(stale, dict(slots_t), dict(env_t))]
        insns = f.insns[blk]
        ended = False
        for ins in insns[start:]:
            if ins is ld:
                best = max([best] + [sl for (sl, _s, _e) in states])
                if best == 2:
                    return True, 2
                # A clean arrival does NOT end the path: the load does not
                # change the slot, and the next iteration's arrival after the
                # back-edge poll is the #11590 loop-carried window.
                states = [x for x in states if x[0] == 0]
                if not states:
                    ended = True
                    break
                continue
            if store_re.match(ins.text):
                # Another store of the slot: its own window is checked
                # separately, from that store.
                ended = True
                break
            t = ins.text
            lm = _FLAG_LOAD_RE.match(t)
            sm = _FLAG_STORE_RE.match(t)
            collects = _collecting_insn(ins)
            bm_ = _I1_LOGIC_RE.match(t)
            nxt = []
            for (sl, slots, env) in states:
                if ins.result is not None:
                    env.pop(ins.result, None)
                if lm and lm.group(2) in cells:
                    cell, dst = lm.group(2), lm.group(1)
                    v = slots.get(cell)
                    if v is None:
                        for vv in (0, 1):
                            s2 = dict(slots)
                            s2[cell] = vv
                            e2 = dict(env)
                            e2[dst] = vv
                            nxt.append((sl, s2, e2))
                        continue
                    env[dst] = v
                elif sm and sm.group(2) in cells:
                    val, cell = sm.group(1).strip(), sm.group(2)
                    if val in ("true", "1"):
                        slots[cell] = 1
                    elif val in ("false", "0"):
                        slots[cell] = 0
                    elif val.startswith("%") and val[1:] in env:
                        slots[cell] = env[val[1:]]
                    elif val.startswith("%"):
                        for vv in (0, 1):
                            s2 = dict(slots)
                            s2[cell] = vv
                            e2 = dict(env)
                            e2[val[1:]] = vv
                            nxt.append((sl, s2, e2))
                        continue
                    else:
                        slots.pop(cell, None)
                elif bm_ and ins.result is not None:
                    v = _eval_i1(bm_.group(1), bm_.group(2), bm_.group(3), env)
                    if v is not None:
                        env[ins.result] = v
                elif collects:
                    sl = max(sl, 2 if is_mover(ins.callee) else 1)
                nxt.append((sl, slots, env))
            states = nxt
        if ended:
            continue
        bm = _BR_COND_REG_RE.match(insns[-1].text) if insns else None
        succs = f.succs[blk]
        for (sl, slots, env) in states:
            targets = succs
            if bm and bm.group(1) in env:
                lab = bm.group(2) if env[bm.group(1)] else bm.group(3)
                if lab in succs:
                    targets = (lab,)
            st_t = tuple(sorted(slots.items()))
            en_t = tuple(sorted(env.items()))
            for s_ in targets:
                work.append((s_, 0, sl, st_t, en_t))
    return (best > 0), best


def check_func_unrooted_allocas(module, f, want_moving_only=False,
                                poll_reaching=frozenset(), source_opts=None,
                                exempt_counts=None, discharged=None):
    source_opts = source_opts or {}
    if not f.blocks:
        return []

    bound = set()
    allocas = {}          # reg -> Insn
    def_of = {}
    for b in f.blocks:
        for ins in f.insns[b]:
            m = BIND_RE.search(ins.text)
            if m:
                bound.add(m.group(2))
            am = ALLOCA_RE.match(ins.text)
            if am and any(am.group(2).strip().startswith(t)
                          for t in GC_CAPABLE_ALLOCA_TYPES):
                allocas[am.group(1)] = ins
            if ins.result:
                def_of[ins.result] = ins
    if not allocas:
        return []

    # Alloca-typed registers that leak their ADDRESS to a call cannot be
    # reasoned about locally — the callee may root them. Exclude them rather
    # than report a guess.
    escaped = set()
    for b in f.blocks:
        for ins in f.insns[b]:
            if ins.callee is None:
                continue
            for r in operand_regs(ins.text):
                if r in allocas:
                    escaped.add(r)

    idom = dominators(f)
    stores = defaultdict(list)   # alloca -> [Insn]
    loads = defaultdict(list)    # alloca -> [Insn]
    for b in f.blocks:
        for ins in f.insns[b]:
            sm = STORE_RE.match(ins.text)
            if sm and sm.group(3) in allocas:
                stores[sm.group(3)].append(ins)
            lm = LOAD_FROM_RE.search(ins.text)
            if lm and lm.group(1) in allocas:
                loads[lm.group(1)].append(ins)

    # Reaching definitions for local slots. A function-wide union would let a
    # later heap-valued store taint a preceding numeric copy. The finite
    # store-set lattice converges across loops and preserves per-load order.
    block_in = {b: {} for b in f.blocks}
    block_out = {b: {} for b in f.blocks}

    def merge_slot_states(states):
        merged = defaultdict(set)
        for state in states:
            for slot, values in state.items():
                merged[slot].update(values)
        return {slot: values for slot, values in merged.items()}

    def transfer_slot_state(block, state):
        state = {slot: set(values) for slot, values in state.items()}
        for ins in f.insns[block]:
            sm = STORE_RE.match(ins.text)
            if sm and sm.group(3) in allocas:
                value = sm.group(2).strip()
                state[sm.group(3)] = {value[1:]} if value.startswith("%") else set()
        return state

    changed = True
    while changed:
        changed = False
        for block in f.blocks:
            incoming = merge_slot_states(
                block_out[pred] for pred in f.preds[block])
            outgoing = transfer_slot_state(block, incoming)
            if incoming != block_in[block] or outgoing != block_out[block]:
                block_in[block], block_out[block] = incoming, outgoing
                changed = True

    slot_load_sources = {}
    for block in f.blocks:
        state = {slot: set(values) for slot, values in block_in[block].items()}
        for ins in f.insns[block]:
            sm = STORE_RE.match(ins.text)
            if sm and sm.group(3) in allocas:
                value = sm.group(2).strip()
                state[sm.group(3)] = {value[1:]} if value.startswith("%") else set()
            lm = LOAD_FROM_RE.search(ins.text)
            if ins.result and lm and lm.group(1) in allocas:
                slot_load_sources[ins.result] = set(state.get(lm.group(1), ()))
    array_loads = _array_element_loads(f, def_of)

    store_blocks = defaultdict(set)   # alloca -> blocks that (re)store it
    for reg_, sts in stores.items():
        for st_ in sts:
            store_blocks[reg_].add(st_.block)

    def window_hits(A, B, reg):
        hits = []
        if A.block == B.block:
            return [c for c in f.insns[A.block]
                    if _collecting_insn(c) and A.idx < c.idx < B.idx]
        hits += [c for c in f.insns[A.block]
                 if _collecting_insn(c) and c.idx > A.idx]
        hits += [c for c in f.insns[B.block]
                 if _collecting_insn(c) and c.idx < B.idx]
        for m_blk in between_blocks(f, A.block, B.block):
            hits += [c for c in f.insns[m_blk] if _collecting_insn(c)]
        # #11590: a slot stored ONCE before a loop and loaded in its body is
        # the same value on every iteration, so a collection anywhere on the
        # back-edge cycle sits between the store and every load after the
        # first. `between_blocks` stops at the load's block (right for an SSA
        # value re-defined per iteration), which hid the packed-range loop's
        # module-global cache: its only moving collector is the slow clone's
        # back-edge `js_gc_loop_safepoint`, AFTER the load.
        cyc = loop_carried_blocks(f, A.block, B.block, store_blocks[reg])
        if cyc is not None:
            hits += [c for c in f.insns[B.block]
                     if _collecting_insn(c) and c.idx > B.idx]
            for m_blk in cyc:
                hits += [c for c in f.insns[m_blk] if _collecting_insn(c)]
        return hits

    def is_mover(callee):
        return (callee == MOVING_POLL or callee in poll_reaching
                or callee in POLL_CAPABLE_RUNTIME)

    flag_cells = None
    out = []
    for reg, alloca_ins in sorted(allocas.items()):
        if reg in bound or reg in escaped:
            continue
        if not stores[reg] or not loads[reg]:
            continue
        reported = False
        # Exemptions are TALLIED, never reported, and they must never
        # short-circuit the store loop: one alloca can be written from an
        # exempt source AND from a real one, and stopping at the exempt store
        # would turn the accounting into a missed hazard.
        exempt_seen = set()
        for st in stores[reg]:
            sm = STORE_RE.match(st.text)
            val = sm.group(2).strip()
            if not val.startswith("%"):
                continue        # a constant seed (`undefined`) names no heap
            origins = heap_value_origins(def_of, val[1:], slot_load_sources,
                                         set(allocas), array_loads)
            hazardous = any(o.result in array_loads
                            or o.callee in ARRAY_VALUE_HELPERS
                            or _is_heap_source(o, **source_opts)
                            for o in origins)
            exemptions = []
            if not hazardous:
                # This site would have been reported before #7210's predicate
                # split. Record WHICH exemption dropped it, so a run that
                # reports zero can be told apart from a run that exempted the
                # whole corpus -- CLAUDE.md hazard 4, applied to the
                # suppression rather than to the check.
                for o in origins:
                    _s, _h, why = classify_heap_source(o, **source_opts)
                    if why is not None:
                        exemptions.append(why.key)
                if not exemptions:
                    continue
            for ld in loads[reg]:
                if not dominates(idom, st.block, ld.block):
                    continue
                if st.block == ld.block and st.idx >= ld.idx:
                    continue
                hits = window_hits(st, ld, reg)
                if not hits:
                    continue
                if hazardous:
                    if flag_cells is None:
                        flag_cells = local_flag_cells(f)
                    feasible, level = None, 2
                    if flag_cells:
                        feasible, level = flag_path_feasible(
                            f, st, ld, reg, flag_cells, is_mover)
                    if feasible is False:
                        # No flag-consistent path: discharged, and TALLIED
                        # (see `flag_path_feasible`).
                        if discharged is not None:
                            discharged.append((module, f.name, reg))
                        continue
                    if feasible and level == 1:
                        # Only non-moving collections reach the load on a
                        # flag-consistent path.
                        hits = [c for c in hits if not is_mover(c.callee)] or hits
                v = UnrootedAlloca(module, f.name, alloca_ins, st, ld, hits,
                                   poll_reaching)
                if want_moving_only and not v.moving:
                    continue
                if hazardous:
                    out.append(v)
                    reported = True
                else:
                    exempt_seen.update(exemptions)
                break
            if reported:
                break
        if exempt_counts is not None:
            for k in sorted(exempt_seen):
                exempt_counts[k] += 1
    return out


# The #7202 shape, and its fix. `@unrooted` is `lower_call/new.rs`'s
# inline-constructor `this` slot before this change: allocated, stored, held
# across a user call, loaded after. `@rooted` is byte-identical with the bind
# added — which is the whole fix, because the collector then rewrites the
# alloca in place and the load below the call is correct.
_SELFTEST_UNROOTED = """\
define double @perry_fn_selftest__unrooted(double %a) {
entry.0:
  %slot = alloca double
  %inst = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 0)
  %box = bitcast i64 %inst to double
  store double %box, ptr %slot
  %ret = call double @perry_fn_user__init(double %a)
  %this = load double, ptr %slot
  ret double %this
}
"""

_SELFTEST_ARRAY_READ_PREFIX = """\
define double @perry_fn_selftest__array_read() {
entry.0:
  %slot = alloca double
  %arr = call i64 @js_array_alloc(i32 1)
  %base = and i64 %arr, 281474976710655
  %header.addr = sub i64 %base, 8
  %header.ptr = inttoptr i64 %header.addr to ptr
  %header = load i32, ptr %header.ptr
  %kind = and i32 %header, 67141887
  %is.array = icmp eq i32 %kind, 1
  %payload.base = sub i64 %base, 8
  %index = zext i32 2 to i64
  %offset = shl i64 %index, 3
  %payload.addr = add i64 %payload.base, %offset
  %payload.ptr = inttoptr i64 %payload.addr to ptr
  %raw = load i64, ptr %payload.ptr
  %boxed = bitcast i64 %raw to double
  store double %boxed, ptr %slot
  call void @js_gc_loop_safepoint()
  %after = load double, ptr %slot
  ret double %after
}
"""

_SELFTEST_ARRAY_HELPER = """\
define double @perry_fn_selftest__array_helper() {
entry.0:
  %slot = alloca double
  %arr = call i64 @js_array_alloc(i32 1)
  %value = call double @js_array_get_f64(i64 %arr, i32 0)
  store double %value, ptr %slot
  call void @js_gc_loop_safepoint()
  %after = load double, ptr %slot
  ret double %after
}
"""

_SELFTEST_SLOT_COPY = """\
define double @perry_fn_selftest__slot_copy() {
entry.0:
  %first = alloca double
  %second = alloca double
  %value = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 0)
  %boxed = bitcast i64 %value to double
  store double %boxed, ptr %first
  %copy1 = load double, ptr %first
  store double %copy1, ptr %second
  call void @js_gc_loop_safepoint()
  %after = load double, ptr %second
  ret double %after
}
"""

_SELFTEST_SLOT_PHI_CYCLE = """\
define double @perry_fn_selftest__slot_phi_cycle(i1 %again) {
entry.0:
  %slot = alloca double
  %value = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 0)
  %boxed = bitcast i64 %value to double
  store double %boxed, ptr %slot
  br label %loop.1
loop.1:
  %joined = phi double [ %boxed, %entry.0 ], [ %joined, %loop.1 ]
  store double %joined, ptr %slot
  br i1 %again, label %loop.1, label %exit.2
exit.2:
  call void @js_gc_loop_safepoint()
  %after = load double, ptr %slot
  ret double %after
}
"""

_SELFTEST_ROOTED_SOURCE_COPY = """\
define double @perry_fn_selftest__rooted_source_copy() {
entry.0:
  %rooted = alloca double
  %unrooted = alloca double
  %value = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 0)
  %boxed = bitcast i64 %value to double
  store double %boxed, ptr %rooted
  call void @js_shadow_slot_bind(i32 0, ptr %rooted)
  %copy = load double, ptr %rooted
  store double %copy, ptr %unrooted
  call void @js_gc_loop_safepoint()
  %after = load double, ptr %unrooted
  ret double %after
}
"""

# #11590: the packed-range loop's module-global cache, reduced. The slot is
# stored ONCE before the loop and loaded in the body; the only MOVING collector
# is the back-edge poll, which runs AFTER the load. A store->load window that
# stops at the load's block sees nothing; the second iteration's load reads
# whatever the first iteration's poll left behind. `@loop_rooted` differs only
# by the bind, the #11590 fix.
_SELFTEST_LOOP_CARRIED = """\
@perry_global_selftest__0 = global double 0.0

define void @perry_fn_selftest__loop_unrooted() {
entry.0:
  %slot = alloca double
  %g = load double, ptr @perry_global_selftest__0
  store double %g, ptr %slot
  br label %cond.1
cond.1:
  %i = phi i32 [ 0, %entry.0 ], [ %n, %poll.3 ]
  %c = icmp slt i32 %i, 80
  br i1 %c, label %body.2, label %exit.4
body.2:
  %d = load double, ptr %slot
  %r = call double @js_dyn_index_set_strict(double %d, double 0.0, double 1.0, i32 0)
  %n = add i32 %i, 1
  br label %poll.3
poll.3:
  call void @js_gc_loop_safepoint()
  br label %cond.1
exit.4:
  ret void
}
"""

_SELFTEST_LOOP_ROOTED = _SELFTEST_LOOP_CARRIED.replace(
    "loop_unrooted", "loop_rooted").replace(
    "  store double %g, ptr %slot\n",
    "  store double %g, ptr %slot\n"
    "  call void @js_shadow_slot_bind(i32 0, ptr %slot)\n")

# The loop region's element base, reduced from `moduleConst` in
# language/array/region-array-facts.ts (shadow lowering). `%base` is an unrooted
# derived address of a module-level array (the global is a registered root the
# collector rewrites). The poll re-derives it only while `%valid` is set, and
# only `%valid` arms load it; the slow arm (taken on odd iterations even while
# the region is valid) clears `%valid` before it calls anything that can
# collect (a POLL_CAPABLE_RUNTIME property read, so a MOVING collection), and
# re-enters the fast arm afterwards only if `%valid` is still set. The plain window reports this
# (store -> poll -> load); flag correlation discharges it. Each `_BAD` variant
# breaks exactly one link and must be reported.
_SELFTEST_FLAG_REFRESH = """\
@perry_global_selftest__arr = global double 0.0

define void @perry_fn_selftest__flag_refresh() {
entry.0:
  %base = alloca i64
  %valid = alloca i1
  %other = alloca i1
  store i1 false, ptr %other
  %g = load double, ptr @perry_global_selftest__arr
  %gb = bitcast double %g to i64
  %h = and i64 %gb, 281474976710655
  %b0 = add i64 %h, 16
  store i64 %b0, ptr %base
  %ok = icmp ne i64 %h, 0
  store i1 %ok, ptr %valid
  br label %cond.1
cond.1:
  %i = phi i32 [ 0, %entry.0 ], [ %n, %done.7 ]
  %c = icmp slt i32 %i, 80
  br i1 %c, label %body.2, label %exit.8
body.2:
  %v = load i1, ptr %valid
  %odd = and i32 %i, 1
  %k = icmp eq i32 %odd, 0
  %go = and i1 %v, %k
  br i1 %go, label %fast.3, label %slow.4
fast.3:
  %bb = load i64, ptr %base
  %p = inttoptr i64 %bb to ptr
  %x = load double, ptr %p
  br label %poll.5
slow.4:
  store i1 false, ptr %valid
  %gb = bitcast double %g to i64
  %r = call double @js_object_get_field_value(i64 %gb, ptr null, i64 0)
  %v3 = load i1, ptr %valid
  br i1 %v3, label %fast.3, label %poll.5
poll.5:
  %n = add i32 %i, 1
  call void @js_gc_loop_safepoint()
  %pv = load i1, ptr %valid
  br i1 %pv, label %refresh.6, label %done.7
refresh.6:
  %g2 = load double, ptr @perry_global_selftest__arr
  %gb2 = bitcast double %g2 to i64
  %h2 = and i64 %gb2, 281474976710655
  %b2 = add i64 %h2, 16
  store i64 %b2, ptr %base
  br label %done.7
done.7:
  br label %cond.1
exit.8:
  ret void
}
"""

# The refresh is skipped: the poll falls straight through.
_SELFTEST_FLAG_REFRESH_SKIPPED = _SELFTEST_FLAG_REFRESH.replace(
    "flag_refresh()", "flag_refresh_skipped()").replace(
    "  br i1 %pv, label %refresh.6, label %done.7\n",
    "  br label %done.7\n")
# The refresh is guarded by a DIFFERENT cell than the use.
_SELFTEST_FLAG_REFRESH_OTHER_CELL = _SELFTEST_FLAG_REFRESH.replace(
    "flag_refresh()", "flag_refresh_other_cell()").replace(
    "  %pv = load i1, ptr %valid\n", "  %pv = load i1, ptr %other\n")
# The slow arm forgets to clear the cell, so the fast arm runs after its call.
_SELFTEST_FLAG_REFRESH_NOT_CLEARED = _SELFTEST_FLAG_REFRESH.replace(
    "flag_refresh()", "flag_refresh_not_cleared()").replace(
    "  store i1 false, ptr %valid\n", "")
# The cell's address escapes to a call: the callee may set it, so it is not a
# cell this function alone writes, and nothing may be inferred from it.
_SELFTEST_FLAG_REFRESH_ESCAPED = _SELFTEST_FLAG_REFRESH.replace(
    "flag_refresh()", "flag_refresh_escaped()").replace(
    "  store i1 false, ptr %valid\n",
    "  store i1 false, ptr %valid\n"
    "  call void @perry_fn_user__touch(ptr %valid)\n")
# The refresh arm and the fall-through are swapped: the base is re-derived only
# when the region is NOT valid, so the fast arm reads it stale.
_SELFTEST_FLAG_REFRESH_INVERTED = _SELFTEST_FLAG_REFRESH.replace(
    "flag_refresh()", "flag_refresh_inverted()").replace(
    "  br i1 %pv, label %refresh.6, label %done.7\n",
    "  br i1 %pv, label %done.7, label %refresh.6\n")

_SELFTEST_ROOTED = """\
define double @perry_fn_selftest__rooted(double %a) {
entry.0:
  %slot = alloca double
  %inst = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 0)
  %box = bitcast i64 %inst to double
  store double %box, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  %ret = call double @perry_fn_user__init(double %a)
  %this = load double, ptr %slot
  ret double %this
}
"""


# The two #7210 exemption shapes, verbatim in the emitted-IR form the triage
# classified. `@class_keys` is `codegen/function.rs`'s `entry_init_load_global`
# cache; `@boxed` is a `js_box_alloc_bits` result parked in a local slot. Both
# are held across a collection point with no bind — i.e. structurally identical
# to `@unrooted` above — and both are NOT hazards, for reasons about the
# allocator rather than about the code shape. They are fixtures so that the
# exemption is proven to fire, and proven to be exactly reversible.
_SELFTEST_EXEMPT_CLASS_KEYS = """\
define double @perry_fn_selftest__class_keys(double %a) {
entry.0:
  %slot = alloca i64
  %keys = load i64, ptr @perry_class_keys_Foo_0
  store i64 %keys, ptr %slot
  %ret = call double @js_gc_loop_safepoint(double %a)
  %k = load i64, ptr %slot
  %obj = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 %k)
  %box = bitcast i64 %obj to double
  ret double %box
}
"""

_SELFTEST_EXEMPT_BOX = """\
define double @perry_fn_selftest__box(double %a) {
entry.0:
  %slot = alloca i64
  %b = call i64 @js_box_alloc_bits(i64 0)
  store i64 %b, ptr %slot
  %ret = call double @js_gc_loop_safepoint(double %a)
  %p = load i64, ptr %slot
  %v = call i64 @js_box_get_bits(i64 %p)
  %box = bitcast i64 %v to double
  ret double %box
}
"""

# ★ The planted GENUINE hazard that keeps the exemptions honest. Same function
# shape as `@class_keys` — an `i64` slot holding a raw array pointer, loaded
# below a user call and fed to `js_object_alloc_class_inline_keys` as `keys` —
# but the pointer comes from `js_array_alloc_with_length`, a NURSERY allocator.
# If a future widening of the exemptions ever suppresses this, the exemption has
# stopped being about the allocator and started being about the code shape,
# which is the failure this whole split exists to prevent.
_SELFTEST_NURSERY_HAZARD = """\
define double @perry_fn_selftest__nursery(double %a) {
entry.0:
  %slot = alloca i64
  %keys = call i64 @js_array_alloc_with_length(i32 3)
  store i64 %keys, ptr %slot
  %ret = call double @js_gc_loop_safepoint(double %a)
  %k = load i64, ptr %slot
  %obj = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 %k)
  %box = bitcast i64 %obj to double
  ret double %box
}
"""

# One slot, written from an EXEMPT source and then from a real one. The
# exemption must tally and get out of the way; if tallying it also ends the
# per-alloca search, the nursery store below it is never examined and the
# accounting has become a missed hazard. That is a bug this file has already
# had once, in the change that introduced the tally.
_SELFTEST_EXEMPT_THEN_HAZARD = """\
define double @perry_fn_selftest__mixed(double %a, i1 %c) {
entry.0:
  %slot = alloca i64
  %keys = load i64, ptr @perry_class_keys_Foo_0
  store i64 %keys, ptr %slot
  %p1 = call double @js_gc_loop_safepoint(double %a)
  %k1 = load i64, ptr %slot
  %fresh = call i64 @js_array_alloc_with_length(i32 3)
  store i64 %fresh, ptr %slot
  %p2 = call double @js_gc_loop_safepoint(double %a)
  %k2 = load i64, ptr %slot
  %obj = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 %k2)
  %box = bitcast i64 %obj to double
  ret double %box
}
"""


# #7240's blind spot, both directions. `%lit` is a load of a string-literal
# handle global — a registered root, so the string is never SWEPT, but an
# evacuating cycle rewrites the global and leaves this register naming
# from-space. It is then passed as a call argument below `js_call_function`,
# which is exactly the registry's `defineApiCall(url, method, …)` shape.
#
# Before the widening `heap_source_kind` returned `None` for that load, so the
# register had no source and the mode reported ZERO over this fixture.
_SELFTEST_STR_HANDLE = """\
define double @perry_fn_selftest__strhandle(double %a) {
entry.0:
  %lit = load double, ptr @perry_mod_.str.3.handle
  %ret = call double @js_call_function(double %a)
  %r = call double @perry_fn_other__callee(double %lit, double %ret)
  ret double %r
}
"""

# The fix's shape: the load is re-emitted BELOW the collection point, so it
# observes the address evacuation wrote back. No runtime call, no temp root —
# `OperandProtection::Reload`.
_SELFTEST_STR_HANDLE_RELOADED = """\
define double @perry_fn_selftest__reload(double %a) {
entry.0:
  %ret = call double @js_call_function(double %a)
  %lit = load double, ptr @perry_mod_.str.3.handle
  %r = call double @perry_fn_other__callee(double %lit, double %ret)
  ret double %r
}
"""


# Executable string images: the handle global is `constant`, so the register
# equals the global for the life of the program and cannot be stale. Same
# body as `_SELFTEST_STR_HANDLE`, plus the definition codegen emits.
_STR_IMAGE_DEF = (
    "@perry_image_literal_0_6869 = weak_odr constant {{ i8, i8, i16, i32, "
    "i32, i32, i32, i32, i32, [3 x i8], i64 }} zeroinitializer, align 8\n"
    "@perry_mod_.str.3.handle = internal unnamed_addr {kw} double bitcast "
    "(i64 add (i64 ptrtoint (ptr getelementptr inbounds nuw (i8, ptr "
    "@perry_image_literal_0_6869, i64 8) to i64), i64 9223090561878065152) "
    "to double)\n\n")
_SELFTEST_STR_HANDLE_IMAGE = (
    _STR_IMAGE_DEF.format(kw="externally_initialized constant")
    + _SELFTEST_STR_HANDLE)
# Negative control: identical, but the handle is a `global` (the dylib /
# runtime-boxed form). It must still report.
_SELFTEST_STR_HANDLE_MUTABLE = (
    _STR_IMAGE_DEF.format(kw="externally_initialized global")
    + _SELFTEST_STR_HANDLE)

# Statepoint form of the same pair: the handle loaded above a safepoint with
# an empty bundle and passed below it (`__SAFEPOINT__` is filled by `_sp()` in
# the self-test, which is defined further down).
_SELFTEST_SP_STR_HANDLE_BODY = """\
define double @perry_fn_selftest__sp_strhandle(double %a) gc "statepoint-example" {
entry.0:
  %lit = load i64, ptr @perry_mod_.str.3.handle, align 8
__SAFEPOINT__
  %r = call double @perry_probe_get(ptr null, i64 0, i64 %lit, i64 0)
  ret double %r
}
"""


# The property-GET window, both directions.
#
# This is the shape at which `--stale-registers` and a run under from-space
# protection disagreed at zod's `clone(schema, def, params)`: the run faulted
# deterministically, the checker classified the window `MOVING: no`, and
# `--moving-only` — the arm `gc-root-dominance.yml` gates on — dropped it. The
# checker was the wrong one. `POLL_CAPABLE_RUNTIME` held
# `js_object_get_field_by_name`, which codegen never emits, and none of the
# three GET entry points it DOES emit.
#
# Reduced from the real emitted IR (perry-codegen `property_get/
# generic_dispatch.rs`'s `pget.recv_ok` block, and the full-outline
# `js_object_get_field_ic` in `object/field_get_set/ic_miss.rs:544`):
# parameter #1 is spilled and bound, loaded into a bare register, and then a
# property read on the RECEIVER runs the generic GET dispatch — which resolves
# a user getter through a transmuted function pointer and can therefore run an
# evacuating minor — before that register is dereferenced.
#
# The bind is what makes this a `slotload` source rather than an invisible one:
# the slot IS rewritten by evacuation, so re-reading it is the fix and holding
# the pre-call register is the bug. Nothing in the fixture is an allocation, so
# the whole verdict rests on the window classification.
#
# The receiver and the key arrive as bare function PARAMETERS on purpose. That
# keeps the fixture to exactly one recognised source — `%def` — so the arms
# below assert one number about one register rather than a total that moves for
# any reason. It also records a second, separate gap honestly: `heap_source_kind`
# has no "incoming pointer parameter" kind, so `%a1` and `%a3` are invisible
# here and would be invisible in a real callee too. That gap is REAL but it is
# not what the zod adjudication turned on — measured over the gate corpus, only
# 4 unspilled parameters are used below a collecting call and all 4 are
# `double`/`i64` arithmetic in typed-f64 specialisations, none a pointer. It
# needs its own change with its own measured hit count.
_SELFTEST_PROPERTY_GET_WINDOW = """\
define double @perry_fn_selftest__clone(double %a1, double %a2, i64 %a3, ptr %key) {
entry.0:
  %d = alloca double
  store double %a2, ptr %d
  call void @js_shadow_slot_bind(i32 1, ptr %d)
  %def = load double, ptr %d
  %rb = bitcast double %a1 to i64
  %rh = and i64 %rb, 281474976710655
  call void @js_typed_feedback_observe_property_get(i64 4242, i64 %rh, i64 %a3)
  %inner = call double @js_object_get_field_slow(i64 %rh, ptr %key)
  %out = call double @perry_fn_other__callee(double %def, double %inner)
  ret double %out
}
"""

# The fix's shape: `%def` is re-read from its shadow slot BELOW the GET
# dispatch, so it observes the address evacuation wrote back. Identical in
# every other respect — if the control reports anything, the check is firing on
# the code shape rather than on the staleness.
_SELFTEST_PROPERTY_GET_RELOADED = """\
define double @perry_fn_selftest__clone_reloaded(double %a1, double %a2, i64 %a3, ptr %key) {
entry.0:
  %d = alloca double
  store double %a2, ptr %d
  call void @js_shadow_slot_bind(i32 1, ptr %d)
  %rb = bitcast double %a1 to i64
  %rh = and i64 %rb, 281474976710655
  call void @js_typed_feedback_observe_property_get(i64 4242, i64 %rh, i64 %a3)
  %inner = call double @js_object_get_field_slow(i64 %rh, ptr %key)
  %def = load double, ptr %d
  %out = call double @perry_fn_other__callee(double %def, double %inner)
  ret double %out
}
"""


# The HANDLE form of the same window: the receiver is un-tagged with `xor`
# (`bits ^ POINTER_TAG`), not masked with `and`. A region-scoped guard keeps
# exactly this register (the object's address) for every access it covers, and
# `root_reload.rs` re-derives it as a transparent `xor`, so the checker must
# follow the same derivation or a handle held across a collecting call is
# invisible. Before the opcode match this was reported only because the text
# "or i64" happens to occur inside "xor i64".
_SELFTEST_XOR_HANDLE_WINDOW = """\
define double @perry_fn_selftest__xor_handle(double %a1, double %a2, i64 %a3, ptr %key) {
entry.0:
  %d = alloca double
  store double %a2, ptr %d
  call void @js_shadow_slot_bind(i32 1, ptr %d)
  %def = load double, ptr %d
  %db = bitcast double %def to i64
  %dh = xor i64 %db, 9222809086901354496
  %rb = bitcast double %a1 to i64
  %rh = and i64 %rb, 281474976710655
  %inner = call double @js_object_get_field_slow(i64 %rh, ptr %key)
  %out = call double @js_object_get_field_by_name_f64(i64 %dh, i64 %a3)
  ret double %out
}
"""

# The fix: the handle is re-derived from the slot BELOW the collecting call.
_SELFTEST_XOR_HANDLE_RELOADED = """\
define double @perry_fn_selftest__xor_handle_reloaded(double %a1, double %a2, i64 %a3, ptr %key) {
entry.0:
  %d = alloca double
  store double %a2, ptr %d
  call void @js_shadow_slot_bind(i32 1, ptr %d)
  %rb = bitcast double %a1 to i64
  %rh = and i64 %rb, 281474976710655
  %inner = call double @js_object_get_field_slow(i64 %rh, ptr %key)
  %def = load double, ptr %d
  %db = bitcast double %def to i64
  %dh = xor i64 %db, 9222809086901354496
  %out = call double @js_object_get_field_by_name_f64(i64 %dh, i64 %a3)
  ret double %out
}
"""


# ------------------------------------------------- the STATEPOINT mode ---
#
# Everything above this line reads the SHADOW-STACK lowering. Since #7370 that
# is not the lowering that ships on any target whose frames the runtime can
# walk. This mode reads the relocation bundles of the native one (#7663).
#
# ## What replaces the bind
#
# There is no `js_shadow_slot_bind` to anchor on — the native lowering emits
# zero of them. A value is a root at a safepoint iff it appears in that
# `gc.statepoint`'s `"gc-live"` operand bundle, and its post-safepoint identity
# is the `gc.relocate` result, not the pre-statepoint SSA value. So
#
#     "the root store must dominate every later collection point"
#
# becomes
#
#     "no register naming a GC object may be USED below a statepoint unless it
#      is the relocated value"
#
# which is the same invariant `--stale-registers` states, re-based on
# statepoints. It is the SECOND half of that sentence that carries the bug
# class: a use of the pre-relocation value below a statepoint is #7192's exact
# shape — a rooted object, a stale pointer, surfacing cycles later as
# "TypeError: value is not a function".
#
# ## Why every statepoint is a collection point, with no NONCOLLECTING appeal
#
# The shadow modes must decide for themselves whether a call can collect, and
# `NONCOLLECTING` is where they can be wrong — a missing entry costs a false
# positive, a WRONG entry costs a missed bug. Under RS4GC that judgement has
# already been made, by LLVM, in the emitted IR: a call that is not
# `gc-leaf-function` gets a statepoint. So this mode does not consult
# `NONCOLLECTING` at all, and a statepoint over `js_write_barrier_root_nanbox`
# (which genuinely cannot collect, and IS in NONCOLLECTING) still counts. That
# is a strict soundness improvement, and it is deliberate: the one-sidedness
# now comes from LLVM's own conservatism rather than from a hand-maintained
# list. `--moving-only` still narrows using POLL_CAPABLE_RUNTIME, because
# "a safepoint" and "a safepoint that runs an EVACUATING minor" remain
# different questions.
#
# ## Two verdict classes, because they have two different fixes
#
#   unrooted   no `ptr addrspace(1)` value in the register's cast chain is in
#              the window statepoint's live bundle. The OBJECT is unprotected:
#              nothing marks it, nothing rewrites it. This is #7207's shape.
#   stale      the object IS in the bundle (so it survives and is relocated),
#              but a raw i64/double copy of its pre-move address is used below.
#              The fix is to re-derive from the relocated value —
#              `OperandProtection::Reload` — not to add a root.
#
# The split is computed from a transparent-cast closure and is therefore
# one-sided in the SAFE direction for the total and the LOOSE direction for the
# split: over-approximating the closure can only move a hit from `unrooted` to
# `stale`, never out of the report.

# A GC reference leaving the tracked domain as ordinary integer bits. The
# tied-register identity crosses the same boundary as ptrtoint; its result
# remains untracked even though its input is a managed pointer.
GC_WORD_PROJECTION = (
    r'(?:ptrtoint\s+|call\s+i64\s+asm\s+"",\s*"=r,0"\s*\()'
    r'ptr\s+addrspace\(1\)\s+%([\w.$]+)(?:\s+to\b|\))'
)
UNMASK_RE = re.compile(r"=\s*" + GC_WORD_PROJECTION)
# The reverse: a raw word re-entering the tracked domain.
REMASK_RE = re.compile(r"=\s*inttoptr\s+\S+\s+%([\w.$]+)\s+to\s+ptr\s+addrspace\(1\)")

# ★ THE TRACKED/UNTRACKED LINE, which is the whole model.
#
# RS4GC relocates `ptr addrspace(1)` SSA values and rewrites every dominated
# use of them. A register of that type is therefore NEVER stale: LLVM owns it.
# A register of any other type that names the same object is invisible to
# RS4GC, is not relocated, and IS stale below a safepoint. Perry's NaN-boxed
# representation means most GC values spend most of their life on the wrong
# side of that line, which is exactly why this mode has anything to say.
#
# Getting this line wrong in the LOOSE direction is not a false positive, it is
# a wall of them. Measured: a forward cast-closure that walked THROUGH
# `inttoptr … to ptr addrspace(1)` reached the relocation `phi` at the top of
# every loop, came back out through the `ptrtoint` below it, and reported the
# RELOCATED value as stale — 21 of 29 `--moving-only` hits on the 21-module
# probe corpus were that one shape, every one of them correct code.
#
# Only three forms produce one in the corpus (`call` — i.e. `gc.relocate` —,
# `phi`, and `inttoptr`); the others are here because LLVM may emit them and a
# missing form silently widens the report. `_untracked_bundle_members` asserts
# the predicate is not narrower than reality: every operand of a `"gc-live"`
# bundle is `ptr addrspace(1)` by construction, so one this cannot recognise is
# a parser gap and is reported as an error rather than absorbed.
AS1_DEF_RE = re.compile(
    r"^\s*%[\w.$]+\s*=\s*(?:"
    r"(?:inttoptr|bitcast|addrspacecast)\b.*\bto\s+ptr\s+addrspace\(1\)\s*$"
    # NB: no `\b` after `addrspace\(1\)`. `)` and the space that follows are
    # both non-word, so there is no boundary between them and the alternative
    # matches nothing -- which `_untracked_bundle_members` reported as 262
    # unrecognised bundle operands the first time this ran, every one of them
    # a `%.N = phi ptr addrspace(1) [ ... ]`. Exactly the dead-alternative
    # failure `--audit-alloc-re` exists for, in a different regex.
    r"|(?:phi|freeze)\s+ptr\s+addrspace\(1\)"
    r'|select\s+i1\s+(?:%[\w.$]+|%"[^"]+"|true|false|poison|undef|zeroinitializer|0|1)\s*,\s*ptr\s+addrspace\(1\)'
    r'|(?:(?:(?:tail|musttail|notail)\s+)?call|invoke)\s+[^%@"]*\bptr\s+addrspace\(1\)\s+[@%(]'
    r"|(?:load|getelementptr)\s+[^%@]*\bptr\s+addrspace\(1\)[,\s]"
    r")")


def tracked_registers(f):
    """Registers LLVM tracks as GC references (`ptr addrspace(1)`-typed)."""
    out = set()
    for b in f.blocks:
        for ins in f.insns[b]:
            if ins.result and AS1_DEF_RE.match(ins.text):
                out.add(ins.result)
    return out


def native_effective_callee(ins, token_callee):
    """The function this instruction's value came out of, seeing through the
    `gc.result` indirection RS4GC introduces."""
    if ins.callee is None:
        return None
    if GC_RESULT_MARK[1:] in ins.callee:
        m = GC_RESULT_RE.search(ins.text)
        return token_callee.get(m.group(1)) if m else None
    return ins.callee


def native_heap_source_kind(ins, token_callee, constant_globals=frozenset()):
    """Classify `ins` as producing a register that may name a GC object.

    `token_callee` maps a statepoint token register to the callee it wraps, so
    a `gc.result` can be attributed to the call that produced it.
    """
    if ins.result is None or ins.is_statepoint:
        return None
    if ins.callee is not None:
        if RELOCATE_MARK[1:] in ins.callee:
            # The relocated value is the SOUND form, not a hazard. Classifying
            # it as a source would report the fix as the bug.
            return None
        callee = native_effective_callee(ins, token_callee)
        if callee is None or callee.startswith("llvm."):
            return None
        # A call with NO statepoint is one LLVM proved is `gc-leaf-function`.
        # Its result is still a value, and `ALLOC_RE`/`ROOT_READ_CALLS` still
        # describe what it hands back.
        if ALLOC_RE.match(callee):
            return "alloc"
        if callee in ROOT_READ_CALLS:
            return "capture" if "capture" in callee else "rootread"
        return None
    if UNMASK_RE.search(ins.text):
        return "unmasked"
    if "= load " in ins.text:
        if loads_constant_global(ins.text, constant_globals):
            return None
        if GLOBAL_ROOT_RE.search(ins.text):
            return "global"
        kind = rewritten_load_kind(ins.text)
        if kind is not None:
            return kind
    return None


def native_immovable_exemption(ins, effective_callee, source_opts):
    """The `IMMOVABLE_SOURCES` entry that exempts this source, if any.

    The allocator determines mobility, independently of the root lowering.
    Share the classification between native and shadow modes. There are
    currently no exemptions: boxes and class-key arrays are GC-managed.
    """
    for src in IMMOVABLE_SOURCES:
        hit = (effective_callee is not None and effective_callee in src.callees)
        if not hit and src.load_re is not None and ins.callee is None:
            hit = bool(src.load_re.search(ins.text))
        if hit:
            return None if source_opts.get(src.knob) else src
    return None


class StatepointHazard:
    __slots__ = ("module", "func", "src", "kind", "use", "statepoints",
                 "rooted", "poll_reaching")

    def __init__(self, module, func, src, kind, use, statepoints, rooted,
                 poll_reaching=frozenset()):
        self.module = module
        self.func = func
        self.src = src
        self.kind = kind
        self.use = use
        self.statepoints = statepoints
        self.rooted = rooted
        self.poll_reaching = poll_reaching

    @property
    def movers(self):
        return sorted({c.callee for c in self.statepoints
                       if c.callee == MOVING_POLL or c.callee in self.poll_reaching
                       or c.callee in POLL_CAPABLE_RUNTIME})

    @property
    def moving(self):
        return bool(self.movers)

    @property
    def kind_class(self):
        return "stale" if self.rooted else "unrooted"

    @property
    def fatal_sink(self):
        return bool(self.use.callee and RECEIVER_SINKS.match(self.use.callee))

    @property
    def fingerprint(self):
        """Same shape as `Violation.fingerprint`, and for the same reasons:
        names only, never registers or line numbers, so an unrelated lowering
        change one instruction above does not churn it."""
        return "{}::{}::{}:{}->{}".format(
            self.module, self.func, self.kind_class, self.kind,
            sorted({c.callee for c in self.statepoints})[0]
            if self.statepoints else "?",
        )


def _is_statepoint(ins):
    return ins.is_statepoint


# `rhs.starts_with("phi ")` is `root_reload.rs`'s own test (it needs the same
# fact: "nothing may be inserted above a phi"). Same split as `operand_regs`.
def _is_phi(ins):
    if ins.callee is not None:
        return False
    body = ins.text.split(" = ", 1)[-1] if " = " in ins.text else ins.text
    return body.strip().startswith("phi ")


_PHI_EDGE_RE = re.compile(
    rf"\[\s*([^,\[\]]+?)\s*,\s*%({LLVM_LABEL_TOKEN})\s*\]"
)


def phi_incoming(ins):
    """`[(operand_text, predecessor_block), ...]` for a `phi`'s incoming
    edges, in LLVM's printed order. `operand_text` is `%reg` for a register
    operand or the constant's own spelling (`0.000000e+00`, `null`, ...) —
    never itself tainted, which is why callers filter on the leading `%`."""
    return [
        (value, llvm_label_name(predecessor))
        for value, predecessor in _PHI_EDGE_RE.findall(ins.text)
    ]


def transparent_use_graph(f):
    """`reg -> [Insn]` for transparent, result-producing users of `reg`.

    Built once per function. The obvious formulation — re-scan every
    instruction on every growth round — is O(sources x instructions x rounds)
    and turns a 149-module corpus into minutes; this makes each closure linear
    in the edges it actually walks.
    """
    graph = defaultdict(list)
    for b in f.blocks:
        for ins in f.insns[b]:
            if ins.result is None or ins.is_statepoint:
                continue
            if not is_transparent(ins):
                continue
            for r in operand_regs(ins.text):
                graph[r].append(ins)
    return graph


def _cast_closure(graph, seed, tracked, stop_at_tracked, phi_all_edges=False):
    """Forward closure of `seed` over bit-level/identity producers.

    With `stop_at_tracked`, a register LLVM tracks terminates the walk: it is
    relocated and its uses rewritten, so nothing derived from it below a
    safepoint is stale.

    `phi_all_edges` changes how a `phi` is admitted. Off (the default, used
    for `reach`'s rooted/stale classification), a phi is transparent like any
    other bit op: any tainted operand taints the result. On (used for
    `chain`, the closure a use is searched in), a phi is admitted only once
    EVERY incoming edge is independently in the closure. A phi with one
    untainted edge does not carry the tainted value into the join on every
    path, so blanket admission over-approximates in the loose direction and
    reports a hazard on an edge the value never crosses — #7664's four
    `unmasked` false positives, all the same `&&`/`||` short-circuit join
    with one safe edge (verified by hand: the join's OTHER edge is a
    safepoint-free straight line from the source to that edge's own
    predecessor, so nothing is actually at risk on the path that carries it).
    The worklist retries a partially-satisfied phi from each operand's own
    arrival — `graph[r]` lists the phi under every one of its operand
    registers — so admission order does not matter.

    This deliberately does not resolve a loop-carried self-referential phi
    (an incoming edge that is the phi's own result, directly or through
    another transparent op): that is a mutual dependency no forward fixpoint
    from empty can break on its own, and it is why `phi_all_edges` is opt-in
    rather than the new default. Measured against it: the native corpus's
    `--statepoints` hit set changes by exactly the four named false
    positives, nothing else — see `changelog.d/`. A single untainted edge
    with its OWN intervening safepoint is still caught, just not through this
    closure — see `_phi_edge_hazard`, which checks each edge's window
    independently of what the others carry.
    """
    chain = set(seed)
    q = deque(seed)
    while q:
        r = q.popleft()
        for ins in graph.get(r, ()):
            if ins.result in chain:
                continue
            if stop_at_tracked and ins.result in tracked:
                continue
            if phi_all_edges and _is_phi(ins):
                edges = phi_incoming(ins)
                if not edges or not all(
                        v.strip().startswith("%") and v.strip()[1:] in chain
                        for v, _p in edges):
                    continue
            chain.add(ins.result)
            q.append(ins.result)
    return chain


def _back_closure(def_of, reg, limit=64):
    """Registers `reg` was cast FROM, through identity producers only."""
    seen = set()
    q = deque([reg])
    while q and len(seen) < limit:
        r = q.popleft()
        if r in seen:
            continue
        seen.add(r)
        d = def_of.get(r)
        if d is None or d.is_statepoint:
            continue
        m = UNMASK_RE.search(d.text)
        if m:
            q.append(m.group(1))
            continue
        if is_transparent(d):
            q.extend(operand_regs(d.text))
    return seen


def _untracked_bundle_members(f, tracked):
    """`"gc-live"` operands `AS1_DEF_RE` failed to recognise.

    Non-vacuity for the tracked/untracked predicate. Managed operands are
    spelled `ptr addrspace(1) %r`; direct alloca addresses are immovable stack
    homes. Any other unclassified operand means the predicate is narrower
    than the IR — and a narrow predicate does
    not fail quietly here, it turns correct relocated code into reported
    hazards. Reported as an error rather than absorbed.
    """
    # A stack-home array may also be listed in gc-live. Its AS0 address
    # cannot move; do not pretend that it is an AS1 managed pointer.
    stack_homes = {ins.result for b in f.blocks for ins in f.insns[b]
                   if ins.result and re.match(r"^\s*%[\w.$]+\s*=\s*alloca\b", ins.text)}
    missing = set()
    for b in f.blocks:
        for ins in f.insns[b]:
            if ins.is_statepoint:
                missing.update(r for r in ins.live
                               if r not in tracked and r not in stack_homes)
    return missing


def check_func_statepoints(module, f, want_moving_only=False,
                           poll_reaching=frozenset(), source_opts=None,
                           exempt_counts=None):
    """Registers naming a GC object that are USED below a `gc.statepoint`."""
    source_opts = source_opts or {}
    if not f.blocks:
        return []

    def_of = {}
    token_callee = {}
    n_statepoints = 0
    for b in f.blocks:
        for ins in f.insns[b]:
            if ins.result:
                def_of[ins.result] = ins
            if ins.is_statepoint:
                n_statepoints += 1
                if ins.token:
                    token_callee[ins.token] = ins.callee
    if not n_statepoints:
        # A function LLVM found nothing to instrument. Not a finding: it means
        # this function cannot collect, so nothing in it can be stale.
        return []

    tracked = tracked_registers(f)
    use_graph = transparent_use_graph(f)
    idom = dominators(f)
    phis = [ins for blk in f.blocks for ins in f.insns[blk] if _is_phi(ins)]
    out = []

    for b in f.blocks:
        for src in f.insns[b]:
            kind = native_heap_source_kind(src, token_callee,
                                           f.constant_globals)
            if kind is None:
                continue
            exemption = native_immovable_exemption(
                src, native_effective_callee(src, token_callee), source_opts)
            if exemption is not None:
                # Tallied, never silently dropped: "the corpus is clean" and
                # "the corpus is entirely exempted" must not print the same.
                if exempt_counts is not None:
                    exempt_counts[exemption.key] += 1
                continue
            # TWO closures, because two different questions are being asked.
            #
            # `chain` is the UNTRACKED cast-closure and it is what a stale use
            # is looked for in: it stops the moment the value re-enters
            # `ptr addrspace(1)`, because from there LLVM relocates it and
            # rewrites its uses. Anything derived from the tracked value BELOW
            # a safepoint is derived from the relocated one and is correct.
            # `phi_all_edges=True` so a phi only joins it when every incoming
            # edge is independently tainted — see `_cast_closure`.
            #
            # `reach` crosses that line in both directions and exists only to
            # answer "is the OBJECT in this safepoint's live bundle" — a bundle
            # can only ever name the `ptr addrspace(1)` register, so without
            # crossing, every hit would classify `unrooted` and the split would
            # be decoration. Left at the old blanket phi admission: a phi
            # merging a rooted value with an unrooted one is still worth
            # knowing is reachable from the tracked domain on SOME path.
            chain = _cast_closure(use_graph, {src.result}, tracked,
                                  stop_at_tracked=True, phi_all_edges=True)
            reach = _cast_closure(use_graph, _back_closure(def_of, src.result),
                                  tracked, stop_at_tracked=False)
            as1_chain = reach & tracked

            hit = None
            for bb in f.blocks:
                if not dominates(idom, src.block, bb):
                    continue
                for use in f.insns[bb]:
                    if use.result in chain or is_transparent(use):
                        continue
                    if not uses(use.text, chain):
                        continue
                    # #7738: float arithmetic proves the operand is a raw
                    # number, so a stale copy of it is harmless.
                    if use_proves_numeric(use.text):
                        continue
                    if use.block == src.block and use.idx <= src.idx:
                        continue
                    sps = window_hits_generic(f, src, use, pred=_is_statepoint)
                    if not sps:
                        continue
                    if _protected_by_temp_root(f, src, use, chain):
                        continue
                    rooted = any(as1_chain & set(sp.live) for sp in sps)
                    v = StatepointHazard(module, f.name, src, kind, use, sps,
                                         rooted, poll_reaching)
                    if want_moving_only and not v.moving:
                        continue
                    hit = v
                    break
                if hit is not None:
                    break

            # `chain`'s phi gate (above) requires EVERY edge to be tainted
            # before treating a downstream use as reachable from `src` at
            # all. The single-edge case that excludes on purpose — one
            # tainted operand, with its own intervening safepoint before ITS
            # predecessor's terminator — is still a real hazard, just not one
            # the use-scan above can see once the phi itself is out of
            # `chain`. Check it directly.
            if hit is None:
                hit = _phi_edge_hazard(f, idom, module, f.name, src, kind,
                                       chain, as1_chain, phis, poll_reaching,
                                       want_moving_only)

            if hit is not None:
                out.append(hit)

    out.extend(_tracked_across_statepoint(module, f, def_of, tracked,
                                          use_graph, idom, poll_reaching,
                                          want_moving_only))
    return out


_AS1_BASE_CAST_RE = re.compile(
    r"=\s*(?:inttoptr|bitcast|addrspacecast)\b(.*)\bto\s+ptr\s+addrspace\(1\)\s*$")
_AS1_SELECT_RE = re.compile(r"=\s*select\s+[^,]+,\s*ptr\s+addrspace\(1\)\s+(\S+),"
                            r"\s*ptr\s+addrspace\(1\)\s+(\S+)\s*$")


def _constant_based(reg, def_of, memo, visiting=None):
    """Is every base `reg` can carry a CONSTANT, so RS4GC never relocates it?

    Followed through `phi`, `select`, `freeze`, a pointer cast and a `gep`'s
    base, which are the forms RS4GC's own base-pointer search looks through.
    A cast of a REGISTER into the tracked domain is a base of its own — the
    raw-word re-entry — and answers False. Unreadable forms answer False, so
    a gap here reports a hazard rather than hiding one. A phi cycle back to a
    register still being resolved contributes nothing either way; only the
    top-level answer is memoized, so no optimistic assumption leaks out.
    """
    if reg in memo:
        return memo[reg]
    top = visiting is None
    if top:
        visiting = set()
    elif reg in visiting:
        return True
    visiting.add(reg)

    def const(text):
        text = text.strip()
        if not text.startswith("%"):
            return not operand_regs(text)
        return _constant_based(text[1:], def_of, memo, visiting)

    ins = def_of.get(reg)
    ok = False
    if ins is not None and ins.callee is None:
        body = ins.text.split(" = ", 1)[-1].strip()
        if body.startswith("phi "):
            edges = phi_incoming(ins)
            if edges and len(edges) == body.count("["):
                ok = all(const(v) for v, _p in edges)
        elif body.startswith("freeze "):
            ok = all(const("%" + r) for r in operand_regs(ins.text))
        elif body.startswith("getelementptr"):
            m = re.search(r"ptr\s+addrspace\(1\)\s+(%[\w.$]+|[^%,\s][^,]*?),",
                          body)
            ok = m is not None and const(m.group(1))
        else:
            m = _AS1_SELECT_RE.search(ins.text)
            if m:
                ok = const(m.group(1)) and const(m.group(2))
            else:
                m = _AS1_BASE_CAST_RE.search(ins.text)
                ok = m is not None and not operand_regs(m.group(1))
    if top:
        memo[reg] = ok
    return ok


def _tracked_across_statepoint(module, f, def_of, tracked, use_graph, idom,
                               poll_reaching, want_moving_only):
    """A `ptr addrspace(1)` register used, un-relocated, below a safepoint.

    Everything above stops at the tracked line on the premise that "LLVM owns
    it": RS4GC relocates a tracked register at every safepoint it is live
    across and rewrites every use below to the `gc.relocate`. That premise is
    a property of the IR, not of the type, so it is CHECKED here rather than
    assumed. In conforming RS4GC output this finds nothing: the original
    register's last use is at or above the safepoint, and everything below
    names the relocation. A use of the ORIGINAL register below a safepoint is
    a pointer the collector may have moved (or, outside the bundle, never
    seen at all):

      unrooted  the safepoint's "gc-live" bundle does not name it (or any
                tracked register it was cast from), so nothing marks or
                rewrites the object;
      stale     the bundle names it, the object survives and is relocated,
                but this use reads the pre-move register instead of the
                relocate.

    Without this, a raw word that RE-ENTERS the tracked domain
    (`inttoptr ... to ptr addrspace(1)`) and is then used across a safepoint
    is invisible: the untracked chain stops at the re-entry, and the tracked
    register was taken on trust. That is the shape `--seeded-violations`
    planted at `stack_guard.ok.1` in zod's classic/compat.ts and the gate
    reported 39/40.

    A phi operand is checked on its own incoming edge, the window ending at
    that predecessor's terminator, as `_phi_edge_hazard` does.
    """
    statepoint_blocks = {b for b in f.blocks
                         if any(i.is_statepoint for i in f.insns[b])}
    if not statepoint_blocks:
        return []
    between_cache = {}

    def window_statepoints(A, B):
        if A.block == B.block:
            return [c for c in f.insns[A.block]
                    if c.is_statepoint and A.idx < c.idx < B.idx]
        hits = [c for c in f.insns[A.block]
                if c.is_statepoint and c.idx > A.idx]
        hits += [c for c in f.insns[B.block]
                 if c.is_statepoint and c.idx < B.idx]
        key = (A.block, B.block)
        mids = between_cache.get(key)
        if mids is None:
            mids = [c for m in between_blocks(f, A.block, B.block)
                    if m in statepoint_blocks
                    for c in f.insns[m] if c.is_statepoint]
            between_cache[key] = mids
        return hits + mids

    users = defaultdict(list)
    for b in f.blocks:
        for ins in f.insns[b]:
            for r in operand_regs(ins.text):
                if r in tracked:
                    users[r].append(ins)

    constant_memo = {}
    out = []
    for reg in sorted(users):
        src = def_of.get(reg)
        if src is None:
            continue
        if _constant_based(reg, def_of, constant_memo):
            # RS4GC relocates a value through its BASE; a value whose every
            # base is a constant (`null`, `inttoptr (i64 C to ptr
            # addrspace(1))` — perry's NaN-boxed `undefined` or a number in
            # pointer clothing) names no heap object and is never relocated.
            continue
        as1 = None
        for use in users[reg]:
            if use is src:
                continue
            if _is_phi(use):
                ends = [Insn("", p, len(f.insns[p]))
                        for v, p in phi_incoming(use)
                        if v.strip() == "%" + reg and p in f.insns
                        and dominates(idom, src.block, p)]
            elif dominates(idom, src.block, use.block) and not (
                    use.block == src.block and use.idx <= src.idx):
                ends = [use]
            else:
                ends = []
            for end in ends:
                sps = window_statepoints(src, end)
                if not sps:
                    continue
                if as1 is None:
                    as1 = _cast_closure(use_graph, _back_closure(def_of, reg),
                                        tracked, stop_at_tracked=False) & tracked
                    as1.add(reg)
                rooted = any(as1 & set(sp.live) for sp in sps)
                v = StatepointHazard(module, f.name, src, "tracked", use, sps,
                                     rooted, poll_reaching)
                if want_moving_only and not v.moving:
                    continue
                out.append(v)
                break
            else:
                continue
            break
    return out


def _protected_by_temp_root(f, A, B, chain):
    """A temp-root push / box store of the value inside the window roots it.

    Same rule and same set as the bind-anchored check's `protected()`; both
    mechanisms still exist under native roots (`js_gc_temp_root_push` is a
    runtime side table the collector scans AND rewrites, independent of which
    stack-root lowering codegen picked).
    """
    def scan(blk, lo, hi):
        return any(c.callee in ROOTING_CALLS and uses(c.text, chain)
                   for c in f.insns[blk][lo:hi])
    if A.block == B.block:
        return scan(A.block, A.idx + 1, B.idx)
    if scan(A.block, A.idx + 1, len(f.insns[A.block])):
        return True
    if scan(B.block, 0, B.idx):
        return True
    return any(scan(m_blk, 0, len(f.insns[m_blk]))
               for m_blk in between_blocks(f, A.block, B.block))


def _phi_edge_hazard(f, idom, module, fname, src, kind, chain, as1_chain,
                     phis, poll_reaching, want_moving_only):
    """The single-edge phi hazard `chain`'s `phi_all_edges` gate excludes on
    purpose (#7664).

    A phi operand is used exactly once, on its own incoming edge — the
    restated rule is that the window it is live across ends at that edge's
    predecessor's TERMINATOR, not at the join and not at some downstream real
    use of the merged result (a later use is reached on every OTHER edge
    too, most of which never carried the tainted value at all). So each edge
    is checked on its own, against its own window, independent of what the
    phi's other incoming edges carry.

    `Insn("", pred_block, len(f.insns[pred_block]))` is a zero-cost sentinel
    one past the predecessor's last instruction (its terminator, never
    itself a statepoint) — it lets `window_hits_generic` and
    `_protected_by_temp_root` do the actual window walk unmodified, the same
    two functions the use-scan above calls, just aimed at the edge's end
    instead of a downstream use.
    """
    for phi in phis:
        for val, pred_block in phi_incoming(phi):
            val = val.strip()
            if not val.startswith("%") or val[1:] not in chain:
                continue
            if not dominates(idom, src.block, pred_block):
                # Not reachable from `src` on the path this edge represents —
                # cannot happen for a genuine chain member (SSA use-dominance
                # puts `val`'s definition, and therefore `src`'s block, above
                # `pred_block`), but this reads printed IR, not a proof, so
                # stay defensive rather than assume it.
                continue
            end = Insn("", pred_block, len(f.insns[pred_block]))
            sps = window_hits_generic(f, src, end, pred=_is_statepoint)
            if not sps:
                continue
            if _protected_by_temp_root(f, src, end, chain):
                continue
            rooted = any(as1_chain & set(sp.live) for sp in sps)
            v = StatepointHazard(module, fname, src, kind, phi, sps, rooted,
                                 poll_reaching)
            if want_moving_only and not v.moving:
                continue
            return v
    return None


def statepoint_corpus_stats(parsed):
    """`(statepoints, live_bundles, relocates, live_roots)` over a corpus.

    The subject-liveness numbers. `statepoints` alone is not enough: a corpus
    can be full of safepoints that record nothing, which is what an unrooted
    build looks like, so `live_bundles` and `relocates` are counted separately
    and floored separately.
    """
    n_sp = n_live = n_reloc = n_roots = 0
    unreadable = set()
    for _mod, fs in parsed:
        for f in fs:
            has_sp = False
            for b in f.blocks:
                for ins in f.insns[b]:
                    if ins.is_statepoint:
                        has_sp = True
                        n_sp += 1
                        if ins.live:
                            n_live += 1
                            n_roots += len(ins.live)
                    elif (ins.callee and RELOCATE_MARK[1:] in ins.callee
                          and ins.result):
                        n_reloc += 1
            if has_sp:
                unreadable |= _untracked_bundle_members(f, tracked_registers(f))
    return n_sp, n_live, n_reloc, n_roots, unreadable


def run_statepoints(parsed, poll_reaching, verbose, moving_only, allowlist,
                    max_stale=None, max_unrooted=0, source_opts=None):
    """Report and gate the statepoint mode. Returns an exit status."""
    found = []
    exempt_counts = defaultdict(int)
    for mod, fs in parsed:
        for f in fs:
            found.extend(check_func_statepoints(mod, f, moving_only,
                                                poll_reaching, source_opts,
                                                exempt_counts))
    suppressed, remaining = apply_allowlist(found, allowlist)

    per_class = defaultdict(int)
    per_kind = defaultdict(int)
    per_sink = defaultdict(int)
    for v in found:
        per_class[v.kind_class] += 1
        per_kind[f"{v.kind_class}/{v.kind}"] += 1
        per_sink[v.use.callee or "store"] += 1

    def render(v):
        cs = sorted({c.callee for c in v.statepoints})
        return (
            f"{v.module}::{v.func}   [{v.kind_class}]\n"
            f"  source ({v.kind}): {v.src.text.strip()[:200]}\n"
            f"  stale use        : {v.use.text.strip()[:200]}\n"
            f"  across safepoint : {', '.join(cs[:6])}"
            f"{'  (+%d more)' % (len(cs) - 6) if len(cs) > 6 else ''}\n"
            f"  MOVING           : "
            f"{('YES via ' + ', '.join(v.movers[:3])) if v.moving else 'no'}\n"
            f"  fingerprint      : {v.fingerprint}\n"
        )

    if verbose:
        print("\n".join(render(v) for v in found))
    print(f"=== statepoint hazards: {len(found)}  "
          f"(unrooted: {per_class['unrooted']}, stale: {per_class['stale']})")
    for k, n in sorted(per_kind.items(), key=lambda kv: -kv[1]):
        print(f"  {n:6d}  {k}")
    for k, n in sorted(per_sink.items(), key=lambda kv: -kv[1])[:12]:
        print(f"  {n:6d}  sink={k}")
    if exempt_counts:
        print("=== suppressed by an IMMOVABLE_SOURCES exemption "
              "(#7210: rewritten location, immovable object):")
        by_key = {s.key: s for s in IMMOVABLE_SOURCES}
        for k, n in sorted(exempt_counts.items(), key=lambda kv: -kv[1]):
            src = by_key.get(k)
            knob = f"  (--{src.knob.replace('_', '-')} re-reports these)" if src else ""
            print(f"  {n:6d}  {k}{knob}")
    else:
        print("=== suppressed by an IMMOVABLE_SOURCES exemption: none")
    if allowlist:
        print(f"=== allowlisted: {len(suppressed)} hit(s) across "
              f"{len(allowlist)} entr(y/ies);  unallowed: {len(remaining)}")

    stale = stale_entries(allowlist)
    if stale:
        print("error: allowlist entries matched nothing:", file=sys.stderr)
        for e in stale:
            print(f"  {e.fingerprint}  ({e.issue})", file=sys.stderr)
        return 2

    rc = 0
    # Two budgets, because the two classes are two different populations with
    # two different fixes. Both are BUDGETS rather than allowlists, for the
    # reason `--stale-registers` records: the residual here is a population
    # under triage, not a list of adjudicated sites, and an allowlist entry per
    # site would be forty tombstones nobody re-reads. A budget can only be
    # lowered, and lowering it is the ratchet.
    unrooted_remaining = [v for v in remaining if v.kind_class == "unrooted"]
    stale_remaining = [v for v in remaining if v.kind_class == "stale"]
    if len(unrooted_remaining) > max_unrooted:
        if not verbose:
            print("\n".join(render(v) for v in unrooted_remaining))
        print(f"error: {len(unrooted_remaining)} GC value(s) live across a "
              "gc.statepoint with nothing in that safepoint's \"gc-live\" "
              "bundle naming them, budget is "
              f"{max_unrooted}. Nothing marks or rewrites the object. See "
              "docs/src/internals/gc-rooting-invariant.md.", file=sys.stderr)
        rc = 1
    else:
        print(f"within budget: unrooted {len(unrooted_remaining)} <= "
              f"{max_unrooted}")
    if max_stale is not None:
        if len(stale_remaining) > max_stale:
            if not verbose:
                print("\n".join(render(v) for v in stale_remaining))
            print(f"error: {len(stale_remaining)} stale-across-safepoint "
                  f"use(s), budget is {max_stale}. Lower the count or raise "
                  "--max-stale deliberately.", file=sys.stderr)
            rc = rc or 1
        else:
            print(f"within budget: stale {len(stale_remaining)} <= {max_stale}")
    return rc


# ------------------------------- seeded statepoint violations (real corpus) --
#
# `--self-test` proves the statepoint mode fires on HAND-WRITTEN IR. Necessary,
# not sufficient, and for the reason the bind-anchored seeder already records:
# frozen fixtures keep passing after perry's — or LLVM's — output drifts to a
# shape the parser cannot read, at which point the mode reports a serene zero
# over a corpus it is not analysing.
#
# So the same trick, against the safepoint the native lowering actually uses:
# find a register that names a GC object and is used further down with NO
# safepoint in between (i.e. correct code today), and SPLICE a safepoint into
# the gap.
#
#     %r6  = ptrtoint ptr addrspace(1) %rs4gc.s2 to i64   <-- real
#     %seed = call token ... @js_gc_loop_safepoint ...    <-- spliced in
#     %r7  = and i64 %r6, 281474976710655                  <-- real
#
# Only the safepoint is synthetic; the function, its CFG, the cast chain, the
# `ptr addrspace(1)` domain and the use are all perry-plus-RS4GC output. And
# the spliced callee is `js_gc_loop_safepoint`, which is `MOVING_POLL`, so the
# planted hazard survives `--moving-only` — the configuration the gate ships
# with, not a laxer one.
#
# The seed carries NO `"gc-live"` bundle, which is what makes the planted hit
# `unrooted` rather than `stale`: an empty bundle is exactly "the collector
# would find nothing here".
_SP_SEED = ("  %gcseed.tok = call token (i64, i32, ptr, i32, i32, ...) "
            "@llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0, ptr "
            "elementtype(void ()) @js_gc_loop_safepoint, i32 0, i32 0, i32 0, "
            "i32 0)")

# A source the mode recognises, spelled against the raw text so the seeder does
# not have to build a `Func`. Deliberately narrow: `ptrtoint` off a tracked
# pointer is the shape with the least ambiguity about whether a non-report
# would be correct behaviour.
_SP_SEED_SRC_RE = re.compile(
    r"^\s*%([\w.$]+)\s*=\s*" + GC_WORD_PROJECTION
    + r"(?:(?=\s+i64\s*$)|(?<=\)))")


def _sp_seed_sites(lines):
    """Yield (line index, source register) pairs to splice a safepoint above.

    A site is an unmask followed, later in the SAME basic block, by a plain use
    of the unmasked register, with no safepoint, no relocation and no rooting
    call between them. Every one of those exclusions matters: with a safepoint
    already in the gap the site is reported before the mutation, so the seed
    would prove nothing; with a rooting call in it a non-report is CORRECT and
    would be counted as a miss.
    """
    block_start = 0
    fn_hi = 0
    for i, line in enumerate(lines):
        if line.startswith("define "):
            fn_hi = next((k for k in range(i + 1, len(lines))
                          if lines[k].startswith("}")), len(lines))
            block_start = i + 1
            continue
        if LABEL_RE.match(line) or line.startswith("}"):
            block_start = i + 1
            continue
        if i >= fn_hi:
            continue
        m = _SP_SEED_SRC_RE.match(line)
        if not m:
            continue
        reg = m.group(1)
        block_end = next((k for k in range(i + 1, fn_hi)
                          if LABEL_RE.match(lines[k]) or lines[k].startswith("}")),
                         fn_hi)
        use_at = None
        aliases = {reg}
        for j in range(i + 1, block_end):
            text = lines[j]
            if (STATEPOINT_MARK in text or RELOCATE_MARK in text
                    or any(rc in text for rc in ROOTING_CALLS)):
                use_at = None
                break
            if not uses(text, aliases):
                continue
            probe = Insn(text, "seed", 0)
            if is_transparent(probe):
                if probe.result:
                    aliases.add(probe.result)
                continue
            if probe.result == reg:
                continue
            # Float arithmetic and ordered compares prove the operand is a
            # raw number (`use_proves_numeric`), and the checker exempts
            # exactly those uses. A safepoint planted above one is not a
            # violation, so a non-report there is CORRECT and must not count
            # as a miss; look past it for a use the checker does read.
            if use_proves_numeric(text):
                continue
            use_at = j
            break
        if use_at is not None and use_at > i + 1:
            # Splice ABOVE the use but BELOW the source, so the safepoint lands
            # strictly inside the window.
            yield use_at, reg
        elif use_at == i + 1:
            yield use_at, reg


def seeded_statepoint_test(paths, moving_only, want_sites, verbose=False):
    """Return 0 if every seeded statepoint violation was caught."""
    caught = missed = sites = 0
    misses = []
    with tempfile.TemporaryDirectory() as td:
        mutant = os.path.join(td, "mutant.ll")
        for p in sorted(paths):
            if sites >= want_sites:
                break
            with open(p, "r", errors="replace") as fh:
                lines = fh.read().splitlines()
            try:
                base = _scan_statepoints([p], moving_only)
            except MalformedIR:
                continue
            for at, _reg in _sp_seed_sites(lines):
                if sites >= want_sites:
                    break
                with open(mutant, "w") as fh:
                    fh.write("\n".join(lines[:at] + [_SP_SEED] + lines[at:])
                             + "\n")
                try:
                    after = _scan_statepoints([mutant], moving_only)
                except MalformedIR:
                    continue
                sites += 1
                if len(after) > len(base):
                    caught += 1
                    if verbose:
                        print(f"  seeded {os.path.basename(p)}:{at + 1} -> caught")
                else:
                    missed += 1
                    misses.append(f"{p}:{at + 1}")

    print(f"=== seeded statepoint violations: {sites} planted, {caught} "
          f"caught, {missed} MISSED")
    if sites == 0:
        print("error: could not seed a single violation into the corpus. The "
              "mutator looks for a `ptrtoint ptr addrspace(1)` whose result is "
              "used further down the same block with no safepoint between; "
              "finding none means the IR no longer has the shape this mode "
              "anchors on, so a clean verdict from it would be meaningless.",
              file=sys.stderr)
        return 2
    if sites < want_sites:
        print(f"error: only {sites} seed site(s) found, wanted {want_sites}. "
              "Too narrow a sample to claim the checker still fires.",
              file=sys.stderr)
        return 2
    if missed:
        print("error: the checker did NOT report these seeded violations:",
              file=sys.stderr)
        for m in misses[:20]:
            print(f"  {m}", file=sys.stderr)
        print("A safepoint planted between a GC value and its use went "
              "unreported. The mode is not reading this IR the way it thinks "
              "it is; a clean verdict from it means nothing until this is "
              "explained.", file=sys.stderr)
        return 1
    return 0


def _scan_statepoints(paths, moving_only=False, **source_opts):
    """Statepoint hazards over `paths`."""
    parsed = [(os.path.basename(p), parse_file(p)) for p in sorted(paths)]
    poll_reaching, _known = compute_poll_reaching(
        [f for _m, fs in parsed for f in fs])
    return [v
            for mod, fs in parsed
            for f in fs
            for v in check_func_statepoints(mod, f, moving_only, poll_reaching,
                                            source_opts)]


# --------------------------------------------- statepoint-mode fixtures ---
#
# One printed safepoint, reused by every fixture below so the shape under test
# is the shape LLVM prints. `{live}` is the operand bundle and `{callee}` the
# wrapped call.
_SP_TEMPLATE = (
    "  %{tok} = call token (i64, i32, ptr, i32, i32, ...) "
    "@llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0, ptr "
    "elementtype(void ()) @{callee}, i32 0, i32 0, i32 0, i32 0){live}")


def _sp(tok="tok", callee="js_gc_loop_safepoint", live=()):
    bundle = ""
    if live:
        ops = ", ".join(f"ptr addrspace(1) %{r}" for r in live)
        bundle = f' [ "gc-live"({ops}) ]'
    return _SP_TEMPLATE.format(tok=tok, callee=callee, live=bundle)


# The #7192 shape under native roots: a receiver is unmasked out of the tracked
# domain, a safepoint runs, and the RAW word is dereferenced below it. The
# safepoint's live bundle is EMPTY, so nothing marks or rewrites the object —
# class `unrooted`.
_SELFTEST_SP_UNROOTED = """\
define double @perry_fn_selftest__sp_unrooted(double %a) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1 to i64
__SAFEPOINT__
  %r = call double @js_object_get_field_by_name_f64(i64 %raw, i64 0)
  ret double %r
}
""".replace("__SAFEPOINT__", _sp())

# Identical except the safepoint's bundle NAMES the tracked pointer. The object
# survives and is relocated, so only the raw copy is stale — class `stale`, and
# the fix is a re-derive rather than a root.
_SELFTEST_SP_STALE = """\
define double @perry_fn_selftest__sp_stale(double %a) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1 to i64
__SAFEPOINT__
  %rs4gc.s1.relocated = call coldcc ptr addrspace(1) @llvm.experimental.gc.relocate.p1(token %tok, i32 0, i32 0)
  %r = call double @js_object_get_field_by_name_f64(i64 %raw, i64 0)
  ret double %r
}
""".replace("__SAFEPOINT__", _sp(live=("rs4gc.s1",)))

# The FIX, and the control the whole mode rests on: the unmask happens BELOW
# the safepoint, off the RELOCATED pointer. Byte-identical otherwise. If this
# reports anything, the mode is firing on the code shape rather than on the
# staleness — which is how a checker ends up unable to tell fixed from broken.
_SELFTEST_SP_RELOADED = """\
define double @perry_fn_selftest__sp_reloaded(double %a) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
__SAFEPOINT__
  %rs4gc.s1.relocated = call coldcc ptr addrspace(1) @llvm.experimental.gc.relocate.p1(token %tok, i32 0, i32 0)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1.relocated to i64
  %r = call double @js_object_get_field_by_name_f64(i64 %raw, i64 0)
  ret double %r
}
""".replace("__SAFEPOINT__", _sp(live=("rs4gc.s1",)))

# `_SELFTEST_SP_STALE` with the raw word un-tagged by `xor` before the
# safepoint and only the xor result used below it: the region-guard handle. The
# stale register is the DERIVED one, so the forward closure has to cross the
# `xor` to see it.
_SELFTEST_SP_XOR_STALE = """\
define double @perry_fn_selftest__sp_xor_stale(double %a) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1 to i64
  %h = xor i64 %raw, 9222809086901354496
__SAFEPOINT__
  %rs4gc.s1.relocated = call coldcc ptr addrspace(1) @llvm.experimental.gc.relocate.p1(token %tok, i32 0, i32 0)
  %r = call double @js_object_get_field_by_name_f64(i64 %h, i64 0)
  ret double %r
}
""".replace("__SAFEPOINT__", _sp(live=("rs4gc.s1",)))

# ★★ THE CONTROL FOR THE TRACKED/UNTRACKED LINE, and the one fixture whose
# absence was found by sabotage rather than by design.
#
# An allocation's raw result is cast INTO `ptr addrspace(1)`, carried around a
# loop through the relocation `phi` RS4GC builds, and cast back OUT below the
# loop. Every hop is a "transparent" cast, so a forward closure that does not
# stop at the tracked domain walks the whole circuit and reports the RELOCATED
# value as stale — with a safepoint in the loop body, which is always.
#
# This is not a hypothetical shape: it is what the loop lowering emits, and it
# accounted for 21 of the first 29 `--moving-only` hits measured on a real
# corpus, every one of them correct code. Removing the `stop_at_tracked` guard
# leaves the other seven fixtures GREEN, which is exactly why this one exists.
_SELFTEST_SP_TRACKED_ROUNDTRIP = """\
define double @perry_fn_selftest__sp_roundtrip(double %a) gc "statepoint-example" {
entry.0:
  %tok0 = call token (i64, i32, ptr, i32, i32, ...) @llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0, ptr elementtype(i64 (i32)) @js_array_alloc, i32 1, i32 0, i32 0, i32 0, i32 0)
  %obj = call i64 @llvm.experimental.gc.result.i64(token %tok0)
  %boxed = or i64 %obj, 9222527611924643840
  %d = bitcast i64 %boxed to double
  %rs4gc.b1 = bitcast double %d to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  br label %for.cond.1

for.cond.1:                                       ; preds = %for.body.2, %entry.0
  %v.0 = phi ptr addrspace(1) [ %rs4gc.s1, %entry.0 ], [ %v.0.relocated, %for.body.2 ]
  %n.0 = phi double [ 0.000000e+00, %entry.0 ], [ %n.1, %for.body.2 ]
  %c = fcmp olt double %n.0, 2.000000e+02
  br i1 %c, label %for.body.2, label %for.exit.3

for.body.2:                                       ; preds = %for.cond.1
  %tok1 = call token (i64, i32, ptr, i32, i32, ...) @llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0, ptr elementtype(void ()) @js_gc_loop_safepoint, i32 0, i32 0, i32 0, i32 0) [ "gc-live"(ptr addrspace(1) %v.0) ]
  %v.0.relocated = call coldcc ptr addrspace(1) @llvm.experimental.gc.relocate.p1(token %tok1, i32 0, i32 0)
  %n.1 = fadd double %n.0, 1.000000e+00
  br label %for.cond.1

for.exit.3:                                       ; preds = %for.cond.1
  %raw = ptrtoint ptr addrspace(1) %v.0 to i64
  %r = call double @js_object_get_field_by_name_f64(i64 %raw, i64 0)
  ret double %r
}
"""

# ★ The three things LLVM's PRINTER does that perry's writer never does, in one
# fixture: an `invoke` statepoint whose destinations are on a CONTINUATION
# line, a `landingpad` whose `cleanup` clause is on another, and a label with a
# HYPHEN in it (`split-lp`, which `rewrite-statepoints-for-gc` itself creates).
#
# The differential is the point. Read line-at-a-time, the invoke's block has no
# successor, `eh.cont.1` is unreachable, `dominates()` answers False for every
# pair in it, and the fixture reports ZERO — a silent clean verdict over a
# function the parser could not walk.
_SELFTEST_SP_INVOKE = """\
define double @perry_fn_selftest__sp_invoke(double %a) gc "statepoint-example" personality ptr @perry_eh_personality {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1 to i64
  %tok = invoke token (i64, i32, ptr, i32, i32, ...) @llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0, ptr elementtype(void ()) @js_gc_loop_safepoint, i32 0, i32 0, i32 0, i32 0)
          to label %eh.cont.1 unwind label %eh.lpad.2.split-lp

eh.cont.1:                                        ; preds = %entry.0
  %r = call double @js_object_get_field_by_name_f64(i64 %raw, i64 0)
  ret double %r

eh.lpad.2.split-lp:                               ; preds = %entry.0
  %lpad = landingpad token
          cleanup
  ret double 0.000000e+00
}
"""

# A repsel specialisation whose function and inlined block names LLVM must
# quote. The phi's tainted edge is the quoted block, so this fixture also goes
# false-clean if declarations, branch targets, or phi predecessors disagree on
# how `%"name$part"` is normalized.
_SELFTEST_SP_QUOTED_NAME = """\
define internal double @"perry_fn_selftest__probe$typed_f64"(double %a) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1 to i64
  br i1 true, label %"inlined$pshape.exit", label %safe.1

"inlined$pshape.exit":                            ; preds = %entry.0
__SAFEPOINT__
  br label %join.2

safe.1:                                           ; preds = %entry.0
  br label %join.2

join.2:                                           ; preds = %"inlined$pshape.exit", %safe.1
  %merged = phi i64 [ %raw, %"inlined$pshape.exit" ], [ 0, %safe.1 ]
  %r = call double @js_object_get_field_by_name_f64(i64 %merged, i64 0)
  ret double %r
}
""".replace("__SAFEPOINT__", _sp())

# ★★ The phi-edge false-positive, and its sabotage twin (#7664).
#
# `readCtx`'s actual shape, minimised: an unmasked receiver feeds a
# `js_is_truthy` short-circuit test (which the native mode does NOT special-
# case — see `js_is_truthy` NOT being consulted anywhere in this mode — it
# is simply a plain `call`, never wrapped in a `gc.statepoint`, so it is not
# a collection point by construction, same as production output), then joins
# a value from the OTHER branch at a two-predecessor phi.
#
# SAFE: the safepoint sits on the untainted branch (`then.1`), never on the
# edge that carries `%r2` into the join. Before this fix, blanket phi
# admission taxed the phi's result into `chain` because ONE edge (`%r2`) was
# tainted, and then found `ret double %m` as a "use of chain" reachable via
# `between_blocks(entry.0, join.2)` — which includes `then.1`, the SAFEPOINT
# lives there, on a path the `%r2` edge never actually takes. Zero hazards is
# the whole point of this fixture.
_SELFTEST_SP_PHI_SAFE_EDGE = """\
define double @perry_fn_selftest__sp_phi_safe_edge(double %a, double %b) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1 to i64
  %r2 = bitcast i64 %raw to double
  %c = call i32 @js_is_truthy(double %r2)
  %cc = icmp ne i32 %c, 0
  br i1 %cc, label %then.1, label %join.2

then.1:
__SAFEPOINT__
  %other = call double @js_object_get_field_by_name_f64(i64 0, i64 0)
  br label %join.2

join.2:
  %m = phi double [ %r2, %entry.0 ], [ %other, %then.1 ]
  ret double %m
}
""".replace("__SAFEPOINT__", _sp())

# HAZARD: byte-identical except the safepoint moves onto the TAINTED edge
# itself, between `%r2`'s definition and `entry.0`'s own terminator -- the
# window `_phi_edge_hazard` checks. This is the case the restated rule keeps:
# "operand defined, safepoint runs, then the predecessor's terminator is
# reached." One `unrooted` hazard, or the false-positive fix went too far
# and quietly stopped the mode from seeing a phi-mediated hazard at all.
_SELFTEST_SP_PHI_HAZARD_EDGE = """\
define double @perry_fn_selftest__sp_phi_hazard_edge(double %a, double %b) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %raw = ptrtoint ptr addrspace(1) %rs4gc.s1 to i64
  %r2 = bitcast i64 %raw to double
__SAFEPOINT__
  %c = call i32 @js_is_truthy(double %b)
  %cc = icmp ne i32 %c, 0
  br i1 %cc, label %then.1, label %join.2

then.1:
  %other = call double @js_object_get_field_by_name_f64(i64 0, i64 0)
  br label %join.2

join.2:
  %m = phi double [ %r2, %entry.0 ], [ %other, %then.1 ]
  ret double %m
}
""".replace("__SAFEPOINT__", _sp())

# ★ A raw word that RE-ENTERS the tracked domain, in the stack-guard prologue
# every perry function opens with — the shape `--seeded-violations` missed in
# zod's classic/compat.ts (39/40). The parameter is laundered out through the
# tied-register identity, boxed, and cast back IN with `inttoptr`; the
# re-entered `ptr addrspace(1)` register is then used below a safepoint. The
# untracked chain stops at the re-entry, so before `_tracked_across_statepoint`
# nothing looked at the tracked register's own uses at all.
#
# `__SAFEPOINT__` / `__USE__` vary per arm:
#   clean     no safepoint (the corpus's real shape: the seeder's subject)
#   unrooted  a safepoint with an EMPTY bundle, the original register used
#   stale     the bundle names it and relocates it, the ORIGINAL still used
#   rooted    the bundle names it and the use reads the RELOCATION (control)
_SELFTEST_SP_STACK_GUARD_REENTRY = """\
define double @perry_fn_selftest__sp_stack_guard_reentry(double %a) gc "statepoint-example" {
entry.0:
  %rs4gc.b1 = bitcast double %a to i64
  %rs4gc.s1 = inttoptr i64 %rs4gc.b1 to ptr addrspace(1)
  %lim = load ptr, ptr getelementptr inbounds nuw (i8, ptr @PERRY_AGENT_PTRS, i64 16), align 8
  %spr = call i64 @llvm.read_register.i64(metadata !0)
  %limw = ptrtoint ptr %lim to i64
  %ovf = icmp ult i64 %spr, %limw
  br i1 %ovf, label %stack_guard.overflow.2, label %stack_guard.ok.1

stack_guard.ok.1:                                 ; preds = %entry.0
  %w.rs4o = call i64 asm "", "=r,0"(ptr addrspace(1) %rs4gc.s1) #12
  %w = bitcast i64 %w.rs4o to double
  %rs4gc.b2 = bitcast double %w to i64
  %rs4gc.s2 = inttoptr i64 %rs4gc.b2 to ptr addrspace(1)
__SAFEPOINT__
  %u.rs4o = call i64 asm "", "=r,0"(ptr addrspace(1) __USE__) #12
  %r = call double @js_object_get_field_by_name_f64(i64 %u.rs4o, i64 0)
  ret double %r

stack_guard.overflow.2:                           ; preds = %entry.0
  %tok.ovf = call token (i64, i32, ptr, i32, i32, ...) @llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0, ptr elementtype(void ()) @js_stack_overflow, i32 0, i32 0, i32 0, i32 0)
  unreachable
}
"""
_SP_RELOC_S2 = ("\n  %rs4gc.s2.relocated = call coldcc ptr addrspace(1) "
                "@llvm.experimental.gc.relocate.p1(token %tok, i32 0, i32 0)")


def _stack_guard_reentry(arm):
    sp, use = {
        "clean": ("", "%rs4gc.s2"),
        "unrooted": (_sp(), "%rs4gc.s2"),
        "stale": (_sp(live=("rs4gc.s2",)) + _SP_RELOC_S2, "%rs4gc.s2"),
        "rooted": (_sp(live=("rs4gc.s2",)) + _SP_RELOC_S2,
                   "%rs4gc.s2.relocated"),
    }[arm]
    text = _SELFTEST_SP_STACK_GUARD_REENTRY.replace("__USE__", use)
    if not sp:
        return text.replace("__SAFEPOINT__\n", "")
    return text.replace("__SAFEPOINT__", sp)


# A tracked phi whose every incoming value is a CONSTANT (`inttoptr (i64 C to
# ptr addrspace(1))`: perry's NaN-boxed `undefined`, a number) has no heap
# base, so RS4GC never relocates it and its use below a safepoint is correct —
# the shape language/class/new-local-shadows-class's `main` produced the first time
# `_tracked_across_statepoint` ran over the curated corpus. `__EDGE__` is the
# second incoming value: a constant (clean) or a register re-entering the
# tracked domain (a real base, so the use is an unrooted hazard).
_SELFTEST_SP_CONSTANT_PHI = """\
define double @perry_fn_selftest__sp_constant_phi(i1 %c, i64 %x) gc "statepoint-example" {
entry.0:
  br i1 %c, label %a.1, label %b.2

a.1:                                              ; preds = %entry.0
  br label %join.3

b.2:                                              ; preds = %entry.0
  %re = inttoptr i64 %x to ptr addrspace(1)
  br label %join.3

join.3:                                           ; preds = %b.2, %a.1
  %k = phi ptr addrspace(1) [ inttoptr (i64 9222246136947933185 to ptr addrspace(1)), %a.1 ], [ __EDGE__, %b.2 ]
__SAFEPOINT__
  %w = call i64 asm "", "=r,0"(ptr addrspace(1) %k) #12
  %r = bitcast i64 %w to double
  ret double %r
}
""".replace("__SAFEPOINT__", _sp())


# A `define` whose name this parser cannot read must RAISE, not be skipped.
_SELFTEST_SP_BAD_DEFINE = """\
define double @<mangled>(double %a) {
entry.0:
  ret double %a
}
"""

# One printed statepoint, for the two parser unit arms. Both mistakes it guards
# against were made on the Rust side of this construct and caught there
# (`native_root_coverage`): reading `) @` as the callee names the intrinsic in
# every function, and reading to the first `)` truncates every live set to
# `"ptr addrspace(1"` and reports it empty.
_SELFTEST_SP_PRINTED_LINE = (
    '  %statepoint_token = call token (i64, i32, ptr, i32, i32, ...) '
    '@llvm.experimental.gc.statepoint.p0(i64 2882400000, i32 0, ptr '
    'elementtype(i64 (i64, i64)) @js_object_get_field_by_name_f64, i32 2, '
    'i32 0, i64 %r21, i64 %r25, i32 0, i32 0) [ "gc-live"(ptr addrspace(1) '
    '%rs4gc.s5, ptr addrspace(1) %rs4gc.s4) ]')


def statepoint_self_test():
    """The `--statepoints` half of `--self-test`. Returns True when clean."""
    ok = True

    # --- parser units, both known traps ---------------------------------
    got = statepoint_callee(_SELFTEST_SP_PRINTED_LINE)
    if got != "js_object_get_field_by_name_f64":
        print(f"self-test FAIL: statepoint callee read as {got!r}. `) @` "
              "appears twice on the line and the first belongs to "
              "@llvm.experimental.gc.statepoint.p0; reading that one makes "
              "every safepoint in every function identical and --moving-only "
              "classifies nothing.", file=sys.stderr)
        ok = False
    got = statepoint_live_set(_SELFTEST_SP_PRINTED_LINE)
    if got != ("rs4gc.s5", "rs4gc.s4"):
        print(f"self-test FAIL: live set read as {got!r}. Every operand is "
              "spelled `ptr addrspace(1) %r`, so a scan to the first `)` "
              "truncates the list and reports an EMPTY live set for every "
              "safepoint -- under which every rooted value classifies "
              "`unrooted` and the mode is pure noise.", file=sys.stderr)
        ok = False
    if statepoint_live_set(_sp()) != ():
        print("self-test FAIL: a safepoint with no bundle must have an empty "
              "live set", file=sys.stderr)
        ok = False

    # --- the tracked/untracked predicate, both directions ----------------
    for text, want, why in (
        ("  %.0 = phi ptr addrspace(1) [ %a, %bb ], [ %b, %cc ]", True,
         "a relocation phi is the commonest tracked definition there is; "
         "missing it reported 262 bundle operands as unreadable"),
        ("  %s = inttoptr i64 %b to ptr addrspace(1)", True,
         "the cast INTO the tracked domain"),
        ("  %r = call coldcc ptr addrspace(1) "
         "@llvm.experimental.gc.relocate.p1(token %t, i32 0, i32 0)", True,
         "the relocated value itself"),
        ("  %s = select i1 %c, ptr addrspace(1) null, ptr addrspace(1) %p", True,
         "a pointer select spells the condition type before its result type"),
        ("  %r = tail call coldcc ptr addrspace(1) @relocate()", True,
         "a tail marker does not change the returned pointer type"),
        ("  %r = musttail call ptr addrspace(1) @relocate()", True,
         "a musttail marker keeps the managed result type"),
        ("  %r = notail call ptr addrspace(1) @relocate()", True,
         "a notail marker keeps the managed result type"),
        ("  %r = select i1 %c, i64 0, i64 1", False,
         "an integer select must stay outside the managed domain"),
        ("  %raw = select i1 icmp eq (ptr addrspace(1) null, "
         "ptr addrspace(1) @g), i64 0, i64 1", False,
         "a managed pointer in the condition does not make an integer result managed"),
        ("  %raw = tail call ptr @malloc(i64 64)", False,
         "an AS0 return must not enter the AS1 domain"),
        ("  %raw = ptrtoint ptr addrspace(1) %s to i64", False,
         "the cast OUT of it -- an i64, which LLVM does not relocate. "
         "Classifying it tracked would silence the entire mode"),
        ('  %raw = call i64 asm "", "=r,0"(ptr addrspace(1) %s)', False,
         "the managed pointer is the INPUT; the ordinary i64 result is "
         "not tracked and must not silence a stale use"),
    ):
        if bool(AS1_DEF_RE.match(text)) != want:
            print(f"self-test FAIL: AS1_DEF_RE should{'' if want else ' not'} "
                  f"match {text.strip()!r} -- {why}", file=sys.stderr)
            ok = False

    # A gc-live stack-home address is immovable, but another unknown value
    # must still fail closed; accepting the home must not absorb the unknown.
    from types import SimpleNamespace
    home = SimpleNamespace(result="home", text="%home = alloca [2 x ptr addrspace(1)]",
                           is_statepoint=False)
    raw = SimpleNamespace(result="raw", text="%raw = call ptr @malloc(i64 64)",
                          is_statepoint=False)
    point = SimpleNamespace(result="sp", text="", is_statepoint=True,
                            live=("home", "raw", "unknown"))
    homes_fn = SimpleNamespace(blocks=("entry",), insns={"entry": (home, raw, point)})
    if _untracked_bundle_members(homes_fn, set()) != {"raw", "unknown"}:
        print("self-test FAIL: stack homes must be immovable without absorbing "
              "an unclassified gc-live operand", file=sys.stderr)
        ok = False

    # --- LLVM's trailing annotations are not uses ------------------------
    annotated = ("  %s.relocated = call coldcc ptr addrspace(1) "
                 "@llvm.experimental.gc.relocate.p1(token %t, i32 0, i32 0) "
                 "; (%victim, %victim)")
    if "%victim" in strip_trailing_comment(annotated):
        print("self-test FAIL: a relocation's `; (%orig, %base)` annotation "
              "must be stripped. Left in, every relocated value is reported "
              "stale at its own relocation -- 186 of 326 hits on the first "
              "measured corpus.", file=sys.stderr)
        ok = False
    quoted = '  %x = call i32 @f(ptr @g) ; note "a;b"'
    if strip_trailing_comment('  %x = call i32 @f(ptr @g)') != \
            '  %x = call i32 @f(ptr @g)':
        print("self-test FAIL: a line with no comment must be unchanged",
              file=sys.stderr)
        ok = False
    if ";" in strip_trailing_comment(quoted).split("@g)")[-1]:
        print("self-test FAIL: comment stripping must not keep the comment",
              file=sys.stderr)
        ok = False

    with tempfile.TemporaryDirectory() as td:
        paths = {}
        for name, text in (("unrooted", _SELFTEST_SP_UNROOTED),
                           ("stale", _SELFTEST_SP_STALE),
                           ("reloaded", _SELFTEST_SP_RELOADED),
                           ("invoke", _SELFTEST_SP_INVOKE),
                           ("roundtrip", _SELFTEST_SP_TRACKED_ROUNDTRIP),
                           ("quoted", _SELFTEST_SP_QUOTED_NAME),
                           ("phi_safe_edge", _SELFTEST_SP_PHI_SAFE_EDGE),
                           ("phi_hazard_edge", _SELFTEST_SP_PHI_HAZARD_EDGE),
                           ("xor_stale", _SELFTEST_SP_XOR_STALE)):
            p = os.path.join(td, f"sp_{name}.ll")
            with open(p, "w") as fh:
                fh.write(text)
            paths[name] = p

        # Keep the original checker's coverage of narrow integer casts.
        # A 32-bit projection extended back to a word is still stale after
        # collection; the i64-only seeder must not mistake it for a word.
        narrow_text = Path(paths["stale"]).read_text()
        narrow_text = re.sub(
            r"(%raw = ptrtoint[^\n]+)to i64", r"\1to i32", narrow_text)
        narrow_text = narrow_text.replace(
            "  %r = call double",
            "  %raw.wide = zext i32 %raw to i64\n  %r = call double")
        narrow_text = narrow_text.replace("i64 %raw,", "i64 %raw.wide,")
        narrow = os.path.join(td, "sp_narrow_stale.ll")
        Path(narrow).write_text(narrow_text)
        narrow_hits = _scan_statepoints([narrow], moving_only=True)
        if len(narrow_hits) != 1 or narrow_hits[0].kind_class != "stale":
            print("self-test FAIL: narrow ptrtoint lost its stale use",
                  file=sys.stderr)
            ok = False
        if _SP_SEED_SRC_RE.match(
                "  %raw = ptrtoint ptr addrspace(1) %s to i32"):
            print("self-test FAIL: narrow ptrtoint is not an i64 seed",
                  file=sys.stderr)
            ok = False

        # The production root reload uses a tied register instead of a
        # redundant ptrtoint. It must retain both hazard classes, the safe
        # control and the real-corpus seeder's ability to fail.
        for name, want in (("unrooted", "unrooted"), ("stale", "stale"),
                           ("reloaded", None)):
            text = Path(paths[name]).read_text()
            text = re.sub(
                r"ptrtoint ptr addrspace\(1\) (%[\w.$]+) to i64",
                r'call i64 asm "", "=r,0"(ptr addrspace(1) \1)',
                text,
            )
            typed = os.path.join(td, "sp_typed_" + name + ".ll")
            Path(typed).write_text(text)
            hits = _scan_statepoints([typed], moving_only=True)
            if (want is None and hits) or (want is not None and
                    (len(hits) != 1 or hits[0].kind_class != want)):
                print(f"self-test FAIL: typed reload {name}: "
                      f"{[(h.kind_class, h.kind) for h in hits]}",
                      file=sys.stderr)
                ok = False
            if name == "reloaded":
                if seeded_statepoint_test([typed], True, 1):
                    print("self-test FAIL: typed reload seeder went dark",
                          file=sys.stderr)
                    ok = False

        # Production reloads feed a mask or bitcast before their first real
        # use. The mutator must carry those aliases forward, otherwise its
        # synthetic direct-use control passes while the real corpus goes dark.
        for projection in (
            "  %raw.mask = and i64 %raw, 281474976710655\n"
            "  %raw.alias = xor i64 %raw.mask, 0",
            "  %raw.box = bitcast i64 %raw to double\n"
            "  %raw.alias = bitcast double %raw.box to i64",
        ):
            text = Path(paths["reloaded"]).read_text()
            text = re.sub(
                r"ptrtoint ptr addrspace\(1\) (%[\w.$]+) to i64",
                r'call i64 asm "", "=r,0"(ptr addrspace(1) \1)', text)
            text = text.replace("  %r = call double", projection +
                                "\n  %r = call double")
            text = text.replace("i64 %raw, i64 0)", "i64 %raw.alias, i64 0)")
            aliased = os.path.join(td, "sp_typed_alias.ll")
            Path(aliased).write_text(text)
            if _scan_statepoints([aliased], moving_only=True):
                print("self-test FAIL: clean typed alias control", file=sys.stderr)
                ok = False
            if seeded_statepoint_test([aliased], True, 1):
                print("self-test FAIL: typed alias seeder went dark",
                      file=sys.stderr)
                ok = False

        # A Number reload whose first use is float arithmetic: the checker
        # exempts that use (`use_proves_numeric`), so the mutator must not
        # plant above it -- the correct non-report would count as a miss
        # (Closed World 5d's Number comparator bodies, 4 of 40 seeds). With a
        # real use further down it plants above that one; with none, there
        # is no site at all.
        text = Path(paths["reloaded"]).read_text()
        text = re.sub(
            r"ptrtoint ptr addrspace\(1\) (%[\w.$]+) to i64",
            r'call i64 asm "", "=r,0"(ptr addrspace(1) \1)', text)
        numeric_first = text.replace(
            "  %r = call double",
            "  %raw.box = bitcast i64 %raw to double\n"
            "  %raw.num = fsub double %raw.box, 1.000000e+00\n"
            "  %r = call double").splitlines()
        sites = [at for at, _ in _sp_seed_sites(numeric_first)]
        if [numeric_first[at].lstrip()[:7] for at in sites] != ["%r = ca"]:
            print("self-test FAIL: numeric-first reload seeded at "
                  f"{[numeric_first[at] for at in sites]}", file=sys.stderr)
            ok = False
        numeric_only = text.replace(
            "  %r = call double @js_object_get_field_by_name_f64(i64 %raw, i64 0)",
            "  %raw.box = bitcast i64 %raw to double\n"
            "  %r = fsub double %raw.box, 1.000000e+00").splitlines()
        if "fsub" not in "\n".join(numeric_only):
            print("self-test FAIL: numeric-only fixture did not build",
                  file=sys.stderr)
            ok = False
        sites = [numeric_only[at] for at, _ in _sp_seed_sites(numeric_only)]
        if sites:
            print(f"self-test FAIL: numeric-only reload seeded at {sites}",
                  file=sys.stderr)
            ok = False

        # --- the two classes, and the control -----------------------------
        for name, want_class in (("unrooted", "unrooted"), ("stale", "stale")):
            hits = _scan_statepoints([paths[name]], moving_only=True)
            if len(hits) != 1 or hits[0].kind_class != want_class:
                print(f"self-test FAIL: the {name} fixture must report exactly "
                      f"one {want_class} hazard, got "
                      f"{[(h.kind_class, h.kind) for h in hits]}. The two "
                      "fixtures differ ONLY in whether the safepoint's "
                      "\"gc-live\" bundle names the pointer, which is the "
                      "whole distinction between 'add a root' and 're-derive "
                      "from the relocated value'.", file=sys.stderr)
                ok = False
            elif hits[0].kind != "unmasked":
                print(f"self-test FAIL: the {name} fixture's source is a "
                      f"`ptrtoint ptr addrspace(1)`, got kind {hits[0].kind!r}",
                      file=sys.stderr)
                ok = False
            elif not hits[0].moving:
                print(f"self-test FAIL: the {name} fixture's safepoint wraps "
                      "js_gc_loop_safepoint and MUST classify MOVING, or "
                      "--moving-only -- the arm CI gates on -- drops it and "
                      "the proof is vacuous.", file=sys.stderr)
                ok = False

        hits = _scan_statepoints([paths["xor_stale"]], moving_only=True)
        if len(hits) != 1 or hits[0].kind_class != "stale":
            print("self-test FAIL: a raw word un-tagged by `xor` above a "
                  "safepoint and used below it must report exactly one stale "
                  f"hazard, got {[(h.kind_class, h.kind) for h in hits]}. The "
                  "forward closure must cross `xor`, the handle derivation "
                  "root_reload.rs and region guards use.", file=sys.stderr)
            ok = False

        hits = _scan_statepoints([paths["reloaded"]], moving_only=True)
        if hits:
            print(f"self-test FAIL: re-deriving the raw word from the "
                  f"RELOCATED pointer below the safepoint is the fix, so the "
                  f"control must report 0, got {len(hits)}. A non-zero count "
                  "means the mode cannot tell fixed from broken.",
                  file=sys.stderr)
            ok = False

        # ★★ The tracked/untracked line. Nothing else in this file covers it:
        # removing `stop_at_tracked` from `_cast_closure` leaves every other
        # arm green, which is how this fixture came to be written (by
        # sabotaging the guard and watching the suite pass).
        hits = _scan_statepoints([paths["roundtrip"]], moving_only=True)
        if hits:
            print(f"self-test FAIL: a value carried around a loop through "
                  f"RS4GC's relocation phi and cast back out below it is "
                  f"correct code, so the roundtrip fixture must report 0, got "
                  f"{len(hits)}: {[(h.kind_class, h.kind) for h in hits]}. The "
                  "forward cast-closure has stopped stopping at "
                  "`ptr addrspace(1)`, which reports the RELOCATED value as "
                  "stale -- 21 of the first 29 hits measured on a real corpus, "
                  "all of them correct.", file=sys.stderr)
            ok = False
        # ...and the fixture must still be a live subject: a loop safepoint
        # with a live bundle, and a value that really does make the round trip.
        rt = parse_file(paths["roundtrip"])[0]
        rt_tracked = tracked_registers(rt)
        if not {"v.0", "rs4gc.s1", "v.0.relocated"} <= rt_tracked:
            print("self-test FAIL: the roundtrip fixture's phi, cast-in and "
                  "relocation must all classify as tracked, or the arm above "
                  f"reports 0 for the wrong reason. Tracked: {sorted(rt_tracked)}",
                  file=sys.stderr)
            ok = False

        # ★★ The phi-edge false positive (#7664) and its sabotage twin. Same
        # two-predecessor join, same tainted register, same safepoint -- the
        # ONLY difference between the fixtures is which edge the safepoint
        # sits on. If both report 0, `_phi_edge_hazard` is dead code. If both
        # report 1, the false-positive fix did not actually fix anything.
        hits = _scan_statepoints([paths["phi_safe_edge"]], moving_only=True)
        if hits:
            print(f"self-test FAIL: the phi_safe_edge fixture's tainted "
                  f"register only reaches the join on an edge with NO "
                  f"intervening safepoint -- the other predecessor is where "
                  f"the safepoint lives, and the phi never carries the "
                  f"tainted value in on that edge. Must report 0, got "
                  f"{len(hits)}: {[(h.kind_class, h.kind) for h in hits]}. "
                  "This is #7664's four `unmasked` false positives: blanket "
                  "phi admission conflated 'tainted on one edge' with "
                  "'tainted on every path to every downstream use'.",
                  file=sys.stderr)
            ok = False
        hits = _scan_statepoints([paths["phi_hazard_edge"]], moving_only=True)
        if len(hits) != 1 or hits[0].kind_class != "unrooted":
            print(f"self-test FAIL: the phi_hazard_edge fixture moves the "
                  f"SAME safepoint onto the TAINTED edge, between the "
                  f"operand's definition and its own predecessor's "
                  f"terminator -- a real phi-mediated hazard the restated "
                  f"rule ('a phi operand's window ends at the terminator of "
                  f"its incoming predecessor block') must still catch. Must "
                  f"report exactly one unrooted hazard, got "
                  f"{[(h.kind_class, h.kind) for h in hits]}. If this is 0, "
                  "the false-positive fix above also deleted the mode's "
                  "ability to see a genuine phi-mediated hazard.",
                  file=sys.stderr)
            ok = False

        # #12538: the same unrelocated live GC value across each coercing
        # entry must be moving; its scalar/string-only twin is the control.
        for entry, twin, signature, operands, argc in (
                ("js_string_index_to_i32", "js_string_number_index_to_i32",
                 "i32 (double)", "double 0.0", 1),
                ("js_string_end_index_to_i32", "js_string_number_end_index_to_i32",
                 "i32 (double, i32)", "double 0.0, i32 7", 2),
                ("js_string_search_value_to_string", "js_string_search_string_to_string",
                 "ptr (double, i32)", "double 0.0, i32 0", 2),
                ("js_string_resolve_collator_args", None,
                 "i32 (double, double)", "double 0.0, double 0.0", 2)):
            def fixture_for(arm, callee):
                text = _stack_guard_reentry(arm).replace(
                    "@js_gc_loop_safepoint", "@" + callee)
                sig, ops, n = signature, operands, argc
                if callee == "js_string_search_string_to_string":
                    sig, ops, n = "double (double)", "double 0.0", 1
                return text.replace(
                    "elementtype(void ()) @" + callee + ", i32 0, i32 0, i32 0, i32 0",
                    "elementtype(" + sig + ") @" + callee
                    + f", i32 {n}, i32 0, {ops}, i32 0, i32 0")
            for callee, count in ((entry, 1), (twin, 0)):
                if callee is None:
                    continue
                p = os.path.join(td, "sp_string_coercion.ll")
                fixture = fixture_for("unrooted", callee)
                Path(p).write_text(fixture)
                hits = _scan_statepoints([p], moving_only=True)
                if len(hits) != count:
                    print(f"self-test FAIL: {callee} live across coercion: "
                          f"{len(hits)} hazards, expected {count}", file=sys.stderr)
                    ok = False
            p = os.path.join(td, "sp_string_coercion_relocated.ll")
            Path(p).write_text(fixture_for("rooted", entry))
            if _scan_statepoints([p], moving_only=True):
                print(f"self-test FAIL: {entry} relocated control", file=sys.stderr)
                ok = False

        # ★★ Re-entry into the tracked domain, in the stack-guard prologue
        # (the 39/40 seeded miss in zod's classic/compat.ts). Four arms that
        # differ only in the safepoint's bundle and which register the use
        # reads, plus the real-corpus seeder run over the clean arm: it plants
        # an unbundled safepoint between the re-entered register and its use,
        # which the unfixed checker did not report.
        sg = {}
        for arm in ("clean", "unrooted", "stale", "rooted"):
            p = os.path.join(td, f"sp_stack_guard_{arm}.ll")
            Path(p).write_text(_stack_guard_reentry(arm))
            sg[arm] = _scan_statepoints([p], moving_only=True)
        for arm, want in (("clean", None), ("rooted", None),
                          ("unrooted", "unrooted"), ("stale", "stale")):
            got = [(h.kind_class, h.kind) for h in sg[arm]]
            if (want is None and got) or (want is not None
                                          and got != [(want, "tracked")]):
                print(f"self-test FAIL: stack-guard re-entry arm {arm!r} must "
                      f"report {[(want, 'tracked')] if want else []}, got "
                      f"{got}. A `ptr addrspace(1)` register used below a "
                      "safepoint without going through its relocation is "
                      "a pointer the collector moved (stale) or never saw "
                      "(unrooted); RS4GC's output never contains one, so "
                      "trusting the type instead of checking the uses hides "
                      "exactly the value that re-entered the tracked domain.",
                      file=sys.stderr)
                ok = False
        for edge, want in (
                ("inttoptr (i64 4621256167635550208 to ptr addrspace(1))", []),
                ("%re", [("unrooted", "tracked")])):
            p = os.path.join(td, "sp_constant_phi.ll")
            Path(p).write_text(_SELFTEST_SP_CONSTANT_PHI.replace("__EDGE__", edge))
            got = [(h.kind_class, h.kind)
                   for h in _scan_statepoints([p], moving_only=True)]
            if got != want:
                print(f"self-test FAIL: a tracked phi over {edge!r} must report "
                      f"{want}, got {got}. A value whose every base is a "
                      "constant is never relocated, so its use below a "
                      "safepoint is correct; one register base makes it a "
                      "real pointer again.", file=sys.stderr)
                ok = False
        if seeded_statepoint_test(
                [os.path.join(td, "sp_stack_guard_clean.ll")], True, 1):
            print("self-test FAIL: a safepoint seeded between a re-entered "
                  "tracked register and its use in the stack-guard block went "
                  "unreported -- the zod classic/compat.ts 39/40 miss.",
                  file=sys.stderr)
            ok = False

        # --- LLVM's printed forms: continuation lines, hyphens, quotes ----
        funcs = parse_file(paths["invoke"])
        f = funcs[0]
        if len(f.blocks) != 3:
            print(f"self-test FAIL: the invoke fixture has 3 blocks, parsed "
                  f"{len(f.blocks)}", file=sys.stderr)
            ok = False
        elif f.succs["entry.0"] != {"eh.cont.1", "eh.lpad.2.split-lp"}:
            print("self-test FAIL: an `invoke` whose `to label … unwind label "
                  "…` is on a CONTINUATION line must still produce both CFG "
                  f"edges, got {f.succs['entry.0']!r}. Without them every "
                  "block below the invoke is unreachable, dominance answers "
                  "False everywhere, and the function reports clean.",
                  file=sys.stderr)
            ok = False
        hits = _scan_statepoints([paths["invoke"]], moving_only=True)
        if len(hits) != 1:
            print(f"self-test FAIL: the invoke fixture must report 1 hazard, "
                  f"got {len(hits)}", file=sys.stderr)
            ok = False

        try:
            funcs = parse_file(paths["quoted"])
        except MalformedIR as exc:
            funcs = []
            print(f"self-test FAIL: a QUOTED define name did not parse: {exc}",
                  file=sys.stderr)
            ok = False
        if [f.name for f in funcs] != ["perry_fn_selftest__probe$typed_f64"]:
            print("self-test FAIL: a QUOTED define name (every repsel "
                  "specialisation: `$typed_f64`, `$generic`, `$spec_i32`) must "
                  f"parse, got {[f.name for f in funcs]!r}. 175 of 2452 "
                  "defines in the native corpus were skipped in silence "
                  "before this (zero in the shadow corpus: perry prints those "
                  "names bare, LLVM's printer quotes them).",
                  file=sys.stderr)
            ok = False
        elif funcs[0].blocks != [
                "entry.0", "inlined$pshape.exit", "safe.1", "join.2"]:
            print("self-test FAIL: a quoted basic-block declaration must "
                  "normalize to the same name used by its CFG references, got "
                  f"{funcs[0].blocks!r}", file=sys.stderr)
            ok = False
        elif funcs[0].succs["entry.0"] != {"inlined$pshape.exit", "safe.1"}:
            print("self-test FAIL: a conditional branch to a quoted block "
                  f"must retain both CFG edges, got {funcs[0].succs['entry.0']!r}",
                  file=sys.stderr)
            ok = False
        elif phi_incoming(funcs[0].insns["join.2"][0]) != [
                ("%raw", "inlined$pshape.exit"), ("0", "safe.1")]:
            print("self-test FAIL: a quoted phi predecessor must normalize to "
                  "the declared block name, got "
                  f"{phi_incoming(funcs[0].insns['join.2'][0])!r}",
                  file=sys.stderr)
            ok = False
        if len(_scan_statepoints([paths["quoted"]], moving_only=True)) != 1:
            print("self-test FAIL: the quoted-name fixture carries a planted "
                  "phi-edge hazard through the quoted block and must report it",
                  file=sys.stderr)
            ok = False

        bad = os.path.join(td, "sp_bad_define.ll")
        with open(bad, "w") as fh:
            fh.write(_SELFTEST_SP_BAD_DEFINE)
        try:
            parse_file(bad)
        except MalformedIR:
            pass
        else:
            print("self-test FAIL: a `define` whose name the parser cannot "
                  "read must raise MalformedIR, not be skipped. A skipped "
                  "function reports clean.", file=sys.stderr)
            ok = False

        # Old-page relocation makes the class-keys source movable. A bare
        # cached copy must therefore be reported in the native lowering too.
        ck = os.path.join(td, "sp_class_keys.ll")
        with open(ck, "w") as fh:
            fh.write(_SELFTEST_SP_CLASS_KEYS)
        if len(_scan_statepoints([ck], moving_only=True)) != 1:
            print("self-test FAIL: a bare @perry_class_keys_* copy must be "
                  "reported now that old-page relocation ships enabled.",
                  file=sys.stderr)
            ok = False

        # --- mode/corpus refusal, both directions -------------------------
        #
        # Each mode must REJECT the other's corpus rather than report it clean.
        # The shadow fixture has binds and no safepoints; the statepoint
        # fixtures have safepoints and no binds.
        shadow = os.path.join(td, "shadow.ll")
        with open(shadow, "w") as fh:
            fh.write(_SELFTEST_PLANTED)
        # The three floors are defence in depth, so each has to be asserted
        # ALONE: with the other two relaxed to 0, only `--min-statepoints` can
        # produce the rejection. Asserted together, disabling this floor
        # entirely still exits 2 (via `--min-relocates`) and the arm passes
        # over a hole — which is how this arm was found to be vacuous, by
        # sabotaging the floor and watching the suite stay green.
        if _main_probe(["--statepoints", "--min-statepoints", "1",
                        "--min-relocates", "0", "--min-live-bundles", "0",
                        shadow]) != 2:
            print("self-test FAIL: --min-statepoints ALONE must reject a "
                  "corpus with no safepoints. Reporting it clean is the same "
                  "false green as running --min-binds over the native corpus.",
                  file=sys.stderr)
            ok = False
        if _main_probe(["--statepoints", "--min-statepoints", "1",
                        shadow]) != 2:
            print("self-test FAIL: --statepoints over a corpus with no "
                  "safepoints must exit 2.", file=sys.stderr)
            ok = False
        if _main_probe(["--min-binds", "1", paths["unrooted"]]) != 2:
            print("self-test FAIL: the bind-anchored mode over the NATIVE "
                  "corpus must exit 2 at --min-binds; the native lowering "
                  "emits zero binds by construction.", file=sys.stderr)
            ok = False
        if _main_probe(["--statepoints", "--min-relocates", "50",
                        paths["stale"]]) != 2:
            print("self-test FAIL: --min-relocates must be able to reject a "
                  "corpus. It is the floor that fails when the corpus was "
                  "copied through un-rewritten.", file=sys.stderr)
            ok = False
        if _main_probe(["--statepoints", "--min-live-bundles", "50",
                        paths["stale"]]) != 2:
            print("self-test FAIL: --min-live-bundles must be able to reject a "
                  "corpus. Safepoints that record no roots are what an "
                  "unrooted build looks like.", file=sys.stderr)
            ok = False
        # ...and must NOT reject one that meets them, or it is a gate that
        # always fails.
        if _main_probe(["--statepoints", "--min-statepoints", "1",
                        "--min-relocates", "1", "--min-live-bundles", "1",
                        "--max-unrooted", "1", paths["stale"]]) != 0:
            print("self-test FAIL: --statepoints over a corpus that MEETS "
                  "every floor and is within budget must exit 0.",
                  file=sys.stderr)
            ok = False
        # The budget must bite. Both fixtures together, because the unrooted
        # one deliberately has an EMPTY live bundle and would be turned away by
        # `--min-live-bundles` on its own -- which is that floor working, and
        # is asserted separately above.
        both = [paths["unrooted"], paths["stale"]]
        if _main_probe(["--statepoints", "--max-unrooted", "0"] + both) != 1:
            print("self-test FAIL: --max-unrooted 0 over a corpus with one "
                  "unrooted hazard must exit 1; the budget cannot fail.",
                  file=sys.stderr)
            ok = False
        if _main_probe(["--statepoints", "--max-unrooted", "1"] + both) != 0:
            print("self-test FAIL: --max-unrooted 1 over a corpus with one "
                  "unrooted hazard must exit 0; the budget is off by one.",
                  file=sys.stderr)
            ok = False
        if _main_probe(["--statepoints", "--max-stale", "0", "--max-unrooted",
                        "9", paths["stale"]]) != 1:
            print("self-test FAIL: --max-stale 0 over a fixture with one stale "
                  "hazard must exit 1", file=sys.stderr)
            ok = False
        # Disarmed-knob rule, same as every other mode pairing here.
        for argv in (["--statepoints", "--stale-registers", paths["stale"]],
                     ["--statepoints", "--unrooted-allocas", paths["stale"]],
                     ["--statepoints", "--any-def", paths["stale"]],
                     ["--min-statepoints", "5", paths["stale"]],
                     ["--max-unrooted", "5", paths["stale"]],
                     ["--stale-registers", "--seeded-violations", "5",
                      paths["stale"]],
                     ["--unrooted-allocas", "--seeded-violations", "5",
                      paths["stale"]]):
            if _main_probe(argv) != 2:
                print(f"self-test FAIL: {' '.join(argv[:-1])} must be a usage "
                      "error; a mode flag that is accepted and ignored reads "
                      "as a check that ran.", file=sys.stderr)
                ok = False

        # --- the corpus mutator must be able to manufacture a violation ---
        with open(paths["reloaded"]) as fh:
            clean_lines = fh.read().splitlines()
        sites = list(_sp_seed_sites(clean_lines))
        if not sites:
            print("self-test FAIL: the statepoint mutator found no seed site "
                  "in the reloaded control, which is an unmask followed by a "
                  "use with no safepoint between -- the exact shape it exists "
                  "to find.", file=sys.stderr)
            ok = False
        else:
            at, _reg = sites[0]
            mutant = os.path.join(td, "sp_mutant.ll")
            with open(mutant, "w") as fh:
                fh.write("\n".join(clean_lines[:at] + [_SP_SEED]
                                   + clean_lines[at:]) + "\n")
            if not _scan_statepoints([mutant], moving_only=True):
                print("self-test FAIL: splicing a safepoint between the "
                      "unmask and its use in the CLEAN fixture must produce a "
                      "hazard; the mutator or the mode is broken.",
                      file=sys.stderr)
                ok = False
    return ok


# The #7210 class-keys shape, in native form: the keys global is loaded, a
# safepoint runs, and the raw word is fed to the object allocator. Structurally
# a hazard; not one, because the array is old-arena and the global is a
# registered root.
_SELFTEST_SP_CLASS_KEYS = """\
define double @perry_fn_selftest__sp_class_keys(double %a) gc "statepoint-example" {
entry.0:
  %keys = load i64, ptr @perry_class_keys_Foo_0, align 8
__SAFEPOINT__
  %obj = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 %keys)
  %box = bitcast i64 %obj to double
  ret double %box
}
""".replace("__SAFEPOINT__", _sp())


def _scan_unrooted(paths, moving_only=False, discharged=None, **source_opts):
    """(violations, n_gc_capable_allocas) over `paths`. Sites discharged by
    flag correlation are appended to `discharged` when given."""
    parsed = [(os.path.basename(p), parse_file(p)) for p in sorted(paths)]
    poll_reaching, _known = compute_poll_reaching(
        [f for _m, fs in parsed for f in fs])
    n = 0
    for _m, fs in parsed:
        for f in fs:
            for b in f.blocks:
                for ins in f.insns[b]:
                    am = ALLOCA_RE.match(ins.text)
                    if am and any(am.group(2).strip().startswith(t)
                                  for t in GC_CAPABLE_ALLOCA_TYPES):
                        n += 1
    found = [
        (mod, v)
        for mod, fs in parsed
        for f in fs
        for v in check_func_unrooted_allocas(mod, f, moving_only, poll_reaching,
                                             source_opts,
                                             discharged=discharged)
    ]
    return found, n


def _scan(paths, moving_only, anchor):
    """(violations, n_binds) over `paths`."""
    parsed = [(os.path.basename(p), parse_file(p)) for p in sorted(paths)]
    poll_reaching, _known = compute_poll_reaching(
        [f for _m, fs in parsed for f in fs])
    binds = sum(
        1
        for _m, fs in parsed
        for f in fs
        for b in f.blocks
        for ins in f.insns[b]
        if BIND_RE.search(ins.text)
    )
    found = [
        v
        for mod, fs in parsed
        for f in fs
        for v in check_func(mod, f, moving_only, poll_reaching, anchor)
    ]
    return found, binds


def _stale_probe(path, max_stale):
    """(reported uses, exit status) from --stale-registers over one file."""
    parsed = [(os.path.basename(path), parse_file(path))]
    poll_reaching, _known = compute_poll_reaching(
        [f for _m, fs in parsed for f in fs])
    buf = io.StringIO()
    # Both streams: an over-budget probe is *expected* to print its error, and
    # that line in the self-test transcript reads like a real failure.
    with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
        rc = run_stale(parsed, poll_reaching, False, False, False, max_stale)
    m = re.search(r"stale-register uses: (\d+)", buf.getvalue())
    return (int(m.group(1)) if m else -1), rc


def _stale_kinds_probe(path, moving_only=False):
    """{source kind: count} from --stale-registers over one file.

    The breakdown, not just the total: this widening's whole claim is that a
    specific SOURCE became visible, and a total can move for any reason.
    """
    parsed = [(os.path.basename(path), parse_file(path))]
    poll_reaching, _known = compute_poll_reaching(
        [f for _m, fs in parsed for f in fs])
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
        run_stale(parsed, poll_reaching, False, moving_only, False, None)
    return {k: int(n)
            for n, k in re.findall(r"(\d+)\s+source=(\w+)", buf.getvalue())}


def _main_probe(argv):
    """Exit status of a full `main()` run over `argv` (no `sys.exit`).

    The guards these arms cover live in `main()`'s argument handling rather
    than in a scannable function, and argparse reports a usage error by
    raising `SystemExit(2)`. Driving `main()` is the only way to assert them;
    calling the inner helpers would skip exactly the code under test.
    """
    saved = sys.argv
    buf = io.StringIO()
    try:
        sys.argv = ["gc_root_dominance_check.py"] + list(argv)
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            try:
                return main()
            except SystemExit as exc:
                return exc.code if isinstance(exc.code, int) else 1
    finally:
        sys.argv = saved


def self_test():
    """Assert the checker reports the planted violation and clears the control.

    Returns 0 on success. A gate that never demonstrates a failure is a gate
    that has not been shown to work.
    """
    ok = True
    # Operand identity cannot accept a prefix or drop dot/dollar suffixes.
    for text, regs, expected in (
            ("store i64 %r16, ptr %home", {"r1"}, False),
            ("%r1.rs4p = inttoptr i64 %r16 to ptr", {"r1"}, False),
            ("%r1.rs4p = inttoptr i64 %r16 to ptr", {"r1.rs4p"}, True),
            ("phi i64 [ %.0, %bb$2 ], [ %r16, %bb3 ]", {".0", "bb$2"}, True)):
        if uses(text, regs) != expected:
            print(f"self-test FAIL: whole SSA operand lookup: {text}", file=sys.stderr)
            ok = False
    # Both birth entry points are heap sources through their fast/slow phi.
    # Prove a late store and a missing bind fail, while the rooted/reloaded
    # twin clears. Also prove only the non-leaf call is a collection window.
    for birth in ("perry_birth_class", "perry_birth_empty_array",
                  "perry_birth_empty_array_16", "perry_birth_empty_array_n"):
        fixture = f"""define i64 @birth_control(i1 %fits, ptr %raw) {{
entry.0:
  %home = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  br i1 %fits, label %fast, label %slow
fast:
  %f = call preserve_mostcc i64 @{birth}(ptr %raw) "gc-leaf-function"
  br label %merge
slow:
  %s = call preserve_mostcc i64 @{birth}(ptr null)
  br label %merge
merge:
  %obj = phi i64 [ %f, %fast ], [ %s, %slow ]
  store i64 %obj, ptr %home
  call void @js_shadow_slot_bind(i32 0, ptr %home)
  call void @js_gc_loop_safepoint()
  %fresh = load i64, ptr %home
  ret i64 %fresh
}}
"""
        late = fixture.replace("  call void @js_gc_loop_safepoint()\n", "").replace(
            "  store i64 %obj", "  call void @js_gc_loop_safepoint()\n  store i64 %obj")
        unbound = fixture.replace("  call void @js_shadow_slot_bind(i32 0, ptr %home)\n", "")
        with tempfile.TemporaryDirectory() as td:
            for name, text, want_late, want_unbound in (
                    ("clean", fixture, False, False), ("late", late, True, False),
                    ("unbound", unbound, False, True)):
                path = os.path.join(td, name + ".ll")
                with open(path, "w") as fh:
                    fh.write(text)
                hits, _ = _scan([path], True, "alloc")
                alloca_hits = check_func_unrooted_allocas(path, parse_file(path)[0], want_moving_only=True)
                if bool(hits) != want_late or bool(alloca_hits) != want_unbound:
                    print(f"self-test FAIL: {birth} {name}: late={len(hits)}, "
                          f"unbound={len(alloca_hits)}", file=sys.stderr)
                    ok = False
        for leaf in (False, True):
            call = Insn(f'call preserve_mostcc i64 @{birth}(ptr null)'
                        + (' "gc-leaf-function"' if leaf else ''), "entry", 0)
            if _collecting_insn(call) == leaf or birth not in POLL_CAPABLE_RUNTIME:
                print(f"self-test FAIL: {birth} call-site leaf={leaf}", file=sys.stderr)
                ok = False
    # A finalizer hands back its current rooted receiver, a heap-valued SSA
    # source even though it did not allocate that object. Prove both the late
    # store detector and stale-register detector still see that return value.
    finalizer = """define i64 @perry_fn_selftest__constfn(i64 %receiver) {
entry.0:
  %slot = alloca i64
  call void @js_shadow_frame_enter(i32 1)
  %obj = call i64 @js_object_finalize_constfn_static(i64 %receiver, i32 1, ptr null, i32 1, i32 1, i32 1, i32 0, i64 3, ptr null, i32 1)
  %poll = call double @js_gc_loop_safepoint(double 0.0)
  store i64 %obj, ptr %slot
  call void @js_shadow_slot_bind(i32 0, ptr %slot)
  ret i64 %obj
}
"""
    rooted_finalizer = finalizer.replace(
        "  %poll = call double @js_gc_loop_safepoint(double 0.0)\n", ""
    ).replace(
        "  ret i64 %obj", "  %poll = call double @js_gc_loop_safepoint(double 0.0)\n"
        "  %fresh = load i64, ptr %slot\n  ret i64 %fresh"
    )
    with tempfile.TemporaryDirectory() as td:
        for name, fixture, expected in [("late", finalizer, 1), ("rooted", rooted_finalizer, 0)]:
            path = os.path.join(td, name + ".ll")
            with open(path, "w") as fh:
                fh.write(fixture)
            hits, _ = _scan([path], False, "alloc")
            stale = check_func_stale(path, parse_file(path)[0], moving_only=True)
            if len(hits) != expected or bool(stale) != bool(expected):
                print(f"self-test FAIL: ConstFn {name} return: late roots={len(hits)}, "
                      f"stale={len(stale)}, expected {expected}", file=sys.stderr)
                ok = False
    with tempfile.TemporaryDirectory() as td:
        planted = os.path.join(td, "planted.ll")
        clean = os.path.join(td, "clean.ll")
        broken = os.path.join(td, "broken.ll")
        for p, text in (
            (planted, _SELFTEST_PLANTED),
            (clean, _SELFTEST_CLEAN),
            (broken, _SELFTEST_MALFORMED),
        ):
            with open(p, "w") as fh:
                fh.write(text)

        found, binds = _scan([planted], False, "alloc")
        if len(found) != 2:
            print(f"self-test FAIL: planted fixture -> {len(found)} violations, "
                  "expected 2 (same-block and cross-block forms)", file=sys.stderr)
            ok = False
        if binds != 2:
            print(f"self-test FAIL: planted fixture -> {binds} binds, expected 2",
                  file=sys.stderr)
            ok = False
        if ok and not all(v.moving for v in found):
            print("self-test FAIL: both planted violations reach a moving minor "
                  "(js_call_function / js_gc_loop_safepoint) and must be "
                  "classified MOVING", file=sys.stderr)
            ok = False

        found, binds = _scan([clean], False, "alloc")
        if found:
            print(f"self-test FAIL: control fixture -> {len(found)} violations, "
                  "expected 0", file=sys.stderr)
            ok = False
        if binds != 1:
            print(f"self-test FAIL: control fixture -> {binds} binds, expected 1",
                  file=sys.stderr)
            ok = False

        # Production shadow roots are volatile stores. The qualifier is
        # not the LLVM value type: swallowing it as the type made the value
        # parse as "ptr %obj" and silently skipped both planted hazards.
        for name, fixture, expected in (
            ("volatile_planted", _SELFTEST_PLANTED, 2),
            ("volatile_clean", _SELFTEST_CLEAN, 0),
        ):
            path = os.path.join(td, name + ".ll")
            with open(path, "w") as fh:
                fh.write(fixture.replace("store ptr ", "store volatile ptr "))
            hits, _ = _scan([path], True, "alloc")
            if len(hits) != expected:
                print(f"self-test FAIL: {name}: {len(hits)} violations, "
                      f"expected {expected}", file=sys.stderr)
                ok = False

        # --- #11604: phi edges that REPLACE the value, both directions ------
        #
        # The safe join must clear, and the refinement that clears it must
        # not have blinded the check to a collector on an edge that carries
        # the value, or to one between the join and the bind.
        phi_safe = os.path.join(td, "phi_safe.ll")
        phi_hazard = os.path.join(td, "phi_hazard.ll")
        for p, text in ((phi_safe, _SELFTEST_PHI_SAFE_EDGE),
                        (phi_hazard, _SELFTEST_PHI_HAZARD)):
            with open(p, "w") as fh:
                fh.write(text)
        found, binds = _scan([phi_safe], False, "alloc")
        if found or binds != 1:
            print(f"self-test FAIL: template-coercion join fixture -> "
                  f"{len(found)} violations over {binds} binds, expected 0 "
                  "over 1. The only collecting call is on the arm whose phi "
                  "edge REPLACES the value, so the slot never receives the "
                  "allocation across it (#11604).", file=sys.stderr)
            ok = False
        found, binds = _scan([phi_hazard], False, "alloc")
        got = sorted(v.func for v in found)
        want = ["perry_fn_selftest__after_join",
                "perry_fn_selftest__carrying_edge"]
        if got != want or binds != 2 or not all(v.moving for v in found):
            print(f"self-test FAIL: phi hazard fixture -> {got} over {binds} "
                  f"binds, expected {want} over 2, both MOVING. The phi-edge "
                  "refinement must only drop edges that REPLACE the value; a "
                  "collector on a carrying edge, or after the join, is still "
                  "a late root store.", file=sys.stderr)
            ok = False
        # Same refinement, same two directions, in --stale-registers: the
        # join's store must not read as a stale use of `%v`, and both hazard
        # shapes must still do so.
        n_safe, _rc = _stale_probe(phi_safe, None)
        n_hazard, _rc = _stale_probe(phi_hazard, None)
        if n_safe != 0 or n_hazard != 2:
            print(f"self-test FAIL: --stale-registers over the phi fixtures -> "
                  f"{n_safe} (safe join) / {n_hazard} (hazards), expected 0 / "
                  "2. A use reached only through a phi edge that REPLACES the "
                  "source is not below the replacing arm's collector (#11604); "
                  "a carrying edge's collector, or one after the join, is.",
                  file=sys.stderr)
            ok = False

        # --stale-registers is a diagnostic, so its exit status is asserted
        # from both ends: the default must NOT go red on a corpus that has
        # hits, and --max-stale must actually be able to. A budget nobody has
        # watched fail is a budget that has not been shown to work.
        n_planted, rc_planted = _stale_probe(planted, None)
        if n_planted != 2:
            print(f"self-test FAIL: --stale-registers over the planted fixture "
                  f"-> {n_planted} uses, expected 2", file=sys.stderr)
            ok = False
        if rc_planted != 0:
            print("self-test FAIL: --stale-registers without --max-stale must "
                  f"exit 0 (diagnostic), got {rc_planted}", file=sys.stderr)
            ok = False
        if _stale_probe(planted, 0)[1] != 1:
            print("self-test FAIL: --max-stale 0 over the planted fixture must "
                  "exit 1; the budget cannot fail", file=sys.stderr)
            ok = False
        if _stale_probe(planted, 2)[1] != 0:
            print("self-test FAIL: --max-stale 2 over the planted fixture must "
                  "exit 0; the budget is off by one", file=sys.stderr)
            ok = False
        if _stale_probe(clean, 0) != (0, 0):
            print("self-test FAIL: --max-stale 0 over the control fixture must "
                  "report 0 uses and exit 0", file=sys.stderr)
            ok = False

        # --- the stale mode's own subject-liveness assertion ----------------
        #
        # `--stale-registers` classifies a shadow-slot load as a heap-value
        # source by looking the alloca up in a map built from
        # `js_shadow_slot_bind`. A corpus with no binds therefore has almost no
        # sources, reports `total 0`, and is indistinguishable from a corpus
        # with no stale registers. `--min-binds` is what makes that case an
        # error, and before #7211 the stale path returned above the guard.
        # Both directions, so the guard cannot be "always 2".
        if _main_probe(["--stale-registers", "--min-binds", "50", planted]) != 2:
            print("self-test FAIL: --stale-registers over a corpus with fewer "
                  "than --min-binds root stores must exit 2. The scan's "
                  "shadow-slot sources come from those stores, so a clean "
                  "verdict over zero of them proves nothing.", file=sys.stderr)
            ok = False
        if _main_probe(["--stale-registers", "--min-binds", "2", planted]) != 0:
            print("self-test FAIL: --stale-registers over a corpus that MEETS "
                  "--min-binds must still exit 0 (diagnostic). The guard "
                  "rejects every corpus, which is a gate that always fails.",
                  file=sys.stderr)
            ok = False
        # `--min-funcs` is the BREADTH floor, and it used to be evaluated below
        # the mode branches -- so `--stale-registers` and `--unrooted-allocas`
        # both returned before reaching it and ran to a verdict over a corpus
        # too thin to have exercised anything. A documented liveness control
        # disarmed by a mode flag, inside the script whose job is to catch
        # exactly that. The planted fixture has 2 functions; `--min-funcs 50`
        # must be an error in every mode and `--min-funcs 2` must not be one in
        # any of them, so the guard can be neither skipped nor always-on.
        for mode in (["--stale-registers"], ["--unrooted-allocas"], []):
            label = mode[0] if mode else "(bind-anchored default)"
            if _main_probe(mode + ["--min-funcs", "50", "--min-binds", "1",
                                   planted]) != 2:
                print(f"self-test FAIL: {label} over a 2-function corpus must "
                      "exit 2 at --min-funcs 50. A mode that returns above the "
                      "breadth floor silently disables it.", file=sys.stderr)
                ok = False
        for mode, want in ((["--stale-registers"], 0),
                           (["--unrooted-allocas"], 0),
                           ([], 1)):
            label = mode[0] if mode else "(bind-anchored default)"
            if _main_probe(mode + ["--min-funcs", "2", "--min-binds", "1",
                                   planted]) != want:
                print(f"self-test FAIL: {label} over a corpus that MEETS "
                      f"--min-funcs must exit {want}, not be rejected by the "
                      "breadth floor. A guard that rejects every corpus is a "
                      "gate that always fails.", file=sys.stderr)
                ok = False
        # --- the ALLOC_RE alternative audit, both directions ----------------
        #
        # The auditor is itself a gate, so it gets the same treatment as the
        # rest: prove it reports a planted dead alternative AND clears a live
        # one. Driven off a synthetic symbol set so the arm does not depend on
        # the repository's current contents -- an arm that only passes because
        # today's runtime happens to export the right names would go quiet the
        # moment someone renamed a symbol, which is the case it exists for.
        live_alts = [a for a in alloc_re_alternatives()
                     if re.compile("^(?:%s)$" % a).match("js_object_alloc")
                     or re.compile("^(?:%s)$" % a).match("js_regexp_new")]
        if not live_alts:
            print("self-test FAIL: neither js_object_alloc nor js_regexp_new "
                  "matches any ALLOC_RE alternative; the audit arm below would "
                  "be testing nothing", file=sys.stderr)
            ok = False
        if dead_alloc_alternatives({"js_object_alloc", "js_regexp_new"}) == []:
            print("self-test FAIL: audited against a two-symbol table, almost "
                  "every ALLOC_RE alternative must be reported dead. An empty "
                  "result means the auditor cannot detect a dead alternative "
                  "at all.", file=sys.stderr)
            ok = False
        # And it must clear an alternative that IS covered: build a symbol set
        # from one probe per alternative, and require a clean verdict.
        synthetic = set()
        for a in alloc_re_alternatives():
            # `\w*` -> `x`, `\w+` -> `x`: a concrete name the alternative matches.
            synthetic.add(a.replace(r"\w*", "x").replace(r"\w+", "x"))
        residue = dead_alloc_alternatives(synthetic)
        if residue:
            print(f"self-test FAIL: the auditor reported {len(residue)} "
                  "alternative(s) dead against a symbol set synthesised from "
                  f"the alternatives themselves: {residue}. That is a bug in "
                  "the auditor, not in ALLOC_RE.", file=sys.stderr)
            ok = False
        # --- the POLL_CAPABLE_RUNTIME audit, both directions -----------------
        #
        # Same treatment as the ALLOC_RE auditor above, and for a sharper
        # reason: this set decides the MOVING classification, so a phantom
        # entry is a hole in the arm the CI gate actually runs. Ten of
        # twenty-eight entries were phantoms when the auditor was written, and
        # four of those ten were four different misspellings of "call a JS
        # closure". Driven off synthetic symbol tables so the arm does not pass
        # merely because today's runtime happens to export the right names.
        if dead_poll_capable({"js_gc_loop_safepoint"}) == []:
            print("self-test FAIL: audited against a one-symbol table, almost "
                  "every POLL_CAPABLE_RUNTIME entry must be reported dead. An "
                  "empty result means the auditor cannot detect a phantom "
                  "entry at all.", file=sys.stderr)
            ok = False
        if dead_poll_capable(set(POLL_CAPABLE_RUNTIME)) != []:
            print("self-test FAIL: the auditor reported entries dead against a "
                  "symbol table that is POLL_CAPABLE_RUNTIME itself. That is a "
                  "bug in the auditor, not in the set.", file=sys.stderr)
            ok = False
        if dead_poll_capable(set(POLL_CAPABLE_RUNTIME) |
                             {"js_extra"}) != []:
            print("self-test FAIL: a symbol table that is a strict SUPERSET of "
                  "the set must also come back clean; the auditor is asking "
                  "the wrong containment question.", file=sys.stderr)
            ok = False
        # And the property-GET family specifically: the entries this whole
        # change is about must be in the set, or the fixture arms below are
        # asserting something the classification no longer does.
        _pget_family = {"js_object_get_field_by_name_f64",
                        "js_object_get_field_slow",
                        "js_object_get_field_site_slow",
                        "js_object_get_field_slow",
                        "js_object_get_field_nonptr",
                        "js_typed_feedback_object_get_field_by_name_f64"}
        if not _pget_family <= POLL_CAPABLE_RUNTIME:
            print("self-test FAIL: the emitted property-GET dispatch "
                  f"{sorted(_pget_family - POLL_CAPABLE_RUNTIME)} must stay in "
                  "POLL_CAPABLE_RUNTIME. Codegen emits these and never emits "
                  "js_object_get_field_by_name, so dropping them puts the GET "
                  "half of property access back outside --moving-only.",
                  file=sys.stderr)
            ok = False
        _numeric_index_coercers = {
            "js_string_index_to_i32", "js_string_end_index_to_i32",
        }
        if not _numeric_index_coercers <= POLL_CAPABLE_RUNTIME:
            print("self-test FAIL: tagged string-index coercion helpers must "
                  f"stay poll-capable: {sorted(_numeric_index_coercers - POLL_CAPABLE_RUNTIME)}",
                  file=sys.stderr)
            ok = False

        # A knob that is silently ignored is a disarmed knob -- the same rule
        # `--max-stale` and `--fatal-sinks` already carry, read the other way.
        if _main_probe(["--stale-registers", "--any-def", planted]) != 2:
            print("self-test FAIL: --any-def with --stale-registers must be a "
                  "usage error; the stale scan never consults the anchor, so "
                  "accepting it promises a widening that never happens",
                  file=sys.stderr)
            ok = False
        if _main_probe(["--any-def", planted]) != 1:
            print("self-test FAIL: --any-def WITHOUT --stale-registers must "
                  "still run the bind-anchored check and report the planted "
                  "violations", file=sys.stderr)
            ok = False

        # --- the string-literal handle source, both directions --------------
        #
        # #7240 shipped a codegen fix its own checker could not see. The load
        # of a `__perry_init_strings_*` handle global is a heap-value SOURCE —
        # the global is a registered root that evacuation REWRITES, so a
        # register loaded from it beforehand names from-space. Asserted as a
        # named source rather than as a total, because a total moves for any
        # reason and the claim here is about one specific population.
        strh = os.path.join(td, "strhandle.ll")
        strh_fixed = os.path.join(td, "strhandle_reloaded.ll")
        for p, text in ((strh, _SELFTEST_STR_HANDLE),
                        (strh_fixed, _SELFTEST_STR_HANDLE_RELOADED)):
            with open(p, "w") as fh:
                fh.write(text)

        kinds = _stale_kinds_probe(strh)
        if kinds.get("strhandle", 0) != 1:
            print("self-test FAIL: --stale-registers must report the load of a "
                  "string-literal handle global as source=strhandle. Got "
                  f"{kinds!r}. That load is a registered root the collector "
                  "REWRITES; a register holding it is stale below a collection "
                  "point, and missing it is what made #7240 invisible.",
                  file=sys.stderr)
            ok = False
        # `--moving-only` is the mode `gc-root-dominance.yml` gates on. A source
        # the gate cannot classify as reaching a moving minor is a source the
        # gate cannot fail on, so the raw count alone proves nothing.
        moving_kinds = _stale_kinds_probe(strh, moving_only=True)
        if moving_kinds.get("strhandle", 0) != 1:
            print("self-test FAIL: the planted strhandle use reaches a moving "
                  "minor via js_call_function and must survive --moving-only. "
                  f"Got {moving_kinds!r}", file=sys.stderr)
            ok = False
        if _stale_kinds_probe(strh_fixed).get("strhandle", 0) != 0:
            print("self-test FAIL: re-loading the handle global BELOW the "
                  "collection point is the fix (OperandProtection::Reload), so "
                  "the control fixture must report no strhandle use. The check "
                  "reports every literal load and cannot tell fixed from "
                  "broken.", file=sys.stderr)
            ok = False

        # --- constant (image) string handles are not sources ---------------
        #
        # Positive: a `constant` handle global is never rewritten, so neither
        # mode may report it. Negative: the same handle as a `global` still
        # reports in both modes; without it this check could pass by dropping
        # every strhandle.
        sp_strh_body = _SELFTEST_SP_STR_HANDLE_BODY.replace(
            "__SAFEPOINT__", _sp())
        for label, text, sp_text, want in (
                ("constant", _SELFTEST_STR_HANDLE_IMAGE,
                 _STR_IMAGE_DEF.format(kw="externally_initialized constant")
                 + sp_strh_body, 0),
                ("global", _SELFTEST_STR_HANDLE_MUTABLE,
                 _STR_IMAGE_DEF.format(kw="externally_initialized global")
                 + sp_strh_body, 1)):
            p = os.path.join(td, f"strhandle_{label}.ll")
            sp_p = os.path.join(td, f"sp_strhandle_{label}.ll")
            with open(p, "w") as fh:
                fh.write(text)
            with open(sp_p, "w") as fh:
                fh.write(sp_text)
            got = _stale_kinds_probe(p).get("strhandle", 0)
            if got != want:
                print(f"self-test FAIL: --stale-registers on a {label} "
                      f"string-handle global must report {want} strhandle "
                      f"source(s), got {got}.", file=sys.stderr)
                ok = False
            sp_hits = [h for h in _scan_statepoints([sp_p], moving_only=True)
                       if h.kind == "strhandle"]
            if len(sp_hits) != want or (want and
                                        sp_hits[0].kind_class != "unrooted"):
                print(f"self-test FAIL: statepoint mode on a {label} "
                      f"string-handle global must report {want} unrooted "
                      f"strhandle hazard(s), got "
                      f"{[(h.kind_class, h.kind) for h in sp_hits]}.",
                      file=sys.stderr)
                ok = False

        # --- the property-GET window, both directions -----------------------
        #
        # The zod `clone` adjudication. `--stale-registers` said `MOVING: no`
        # and the from-space protector faulted deterministically on the same
        # site; the checker was wrong, because `POLL_CAPABLE_RUNTIME` named the
        # one GET symbol codegen never emits and none of the three it does.
        #
        # The RAW arm is not the interesting one and never was — the window
        # already reported, it just reported as non-moving, and `--moving-only`
        # is the arm `gc-root-dominance.yml` gates on. So both are asserted,
        # and the second is the one that was red.
        pget = os.path.join(td, "property_get_window.ll")
        pget_fixed = os.path.join(td, "property_get_reloaded.ll")
        for p, text in ((pget, _SELFTEST_PROPERTY_GET_WINDOW),
                        (pget_fixed, _SELFTEST_PROPERTY_GET_RELOADED)):
            with open(p, "w") as fh:
                fh.write(text)

        if _stale_kinds_probe(pget).get("slotload", 0) != 1:
            print("self-test FAIL: --stale-registers must report the shadow-slot "
                  "load held across the generic property-GET dispatch as "
                  f"source=slotload. Got {_stale_kinds_probe(pget)!r}.",
                  file=sys.stderr)
            ok = False
        pget_moving = _stale_kinds_probe(pget, moving_only=True)
        if pget_moving.get("slotload", 0) != 1:
            print("self-test FAIL: the generic property-GET dispatch resolves a "
                  "user getter (object/field_get_set/get_field_by_name.rs:1064) "
                  "and routes a Proxy to js_proxy_get (:84), so a register held "
                  "across it MUST classify MOVING and survive --moving-only. "
                  f"Got {pget_moving!r}. This is the shape that faults under "
                  "under from-space protection at zod's `clone` while "
                  "the checker called the window non-moving; a gate that cannot "
                  "see a live bug is the failure mode this whole file exists "
                  "to avoid.", file=sys.stderr)
            ok = False
        if _stale_kinds_probe(pget_fixed).get("slotload", 0) != 0:
            print("self-test FAIL: re-reading the shadow slot BELOW the GET "
                  "dispatch is the fix, so the control fixture must report no "
                  "slotload use. A non-zero count means the check fires on the "
                  "code shape rather than on the staleness.", file=sys.stderr)
            ok = False

        # The xor-derived HANDLE, both directions (see the fixtures).
        xh = os.path.join(td, "xor_handle_window.ll")
        xh_fixed = os.path.join(td, "xor_handle_reloaded.ll")
        for p, text in ((xh, _SELFTEST_XOR_HANDLE_WINDOW),
                        (xh_fixed, _SELFTEST_XOR_HANDLE_RELOADED)):
            with open(p, "w") as fh:
                fh.write(text)
        for moving_only in (False, True):
            got = _stale_kinds_probe(xh, moving_only=moving_only).get("slotload", 0)
            if got != 1:
                print("self-test FAIL: a receiver handle derived from a shadow "
                      "slot by `xor` (bits ^ POINTER_TAG) and used below the "
                      "generic GET dispatch must report exactly one slotload "
                      f"hazard (moving_only={moving_only}), got {got}. `xor` must "
                      "be a transparent op: root_reload.rs re-derives through it, "
                      "and region-scoped guards hold exactly this register.",
                      file=sys.stderr)
                ok = False
            got = _stale_kinds_probe(xh_fixed, moving_only=moving_only).get("slotload", 0)
            if got != 0:
                print("self-test FAIL: re-deriving the xor handle BELOW the call is "
                      f"the fix; the control must report 0, got {got}.",
                      file=sys.stderr)
                ok = False
        # The matcher itself: opcode and type, never a substring of the line.
        for text, want in (
                ("  %h = xor i64 %b, 9222809086901354496", True),
                ("  %h = or i64 %b, 1", True),
                ("  %h = and i64 %b, 281474976710655", True),
                ("  %h = bitcast double %v to i64", True),
                ("  %h = phi i64 [ %a, %bb1 ], [ %b, %bb2 ]", True),
                ("  %h = add nuw i64 %b, 16", False),
                ("  %h = xor i32 %b, 1", False),
                ("  %h = fadd double %phi.3, %select.1", False),
                ("  store double %bitcast.7, ptr %slot", False),
                ("  %h = load double, ptr %phi.slot", False)):
            if rhs_is_transparent(text) != want:
                print(f"self-test FAIL: rhs_is_transparent({text.strip()!r}) "
                      f"must be {want}: transparency is the instruction's opcode "
                      "and type, not a substring of the line (a register named "
                      "`%phi.3` does not make a load transparent).",
                      file=sys.stderr)
                ok = False

        # Each current property-read entrance must expose stale and reloaded
        # roots identically in the moving-only and unfiltered audits.
        for entry, extra_args in (
                ("js_object_get_field_slow", "ptr %key)"),
                ("js_object_get_field_site_slow", "ptr %key, ptr @read_site)"),
                ("js_object_get_field_value", "ptr %key, i64 4242)"),
                ("js_object_get_field_value_site", "ptr %key, i64 4242, ptr @read_site)"),
                ("js_object_get_field_nonptr", "ptr %key, i64 4242)")):
            for label, source, want in (
                    ("stale", _SELFTEST_PROPERTY_GET_WINDOW, 1),
                    ("reloaded", _SELFTEST_PROPERTY_GET_RELOADED, 0)):
                packed = os.path.join(td, f"property_get_{entry}_{label}.ll")
                source = source.replace(
                    "@js_object_get_field_slow(",
                    "@%s(" % entry).replace(
                    "ptr %key)", extra_args)
                with open(packed, "w") as fh:
                    fh.write(source)
                for moving_only in (False, True):
                    found = _stale_kinds_probe(packed, moving_only=moving_only)
                    if found.get("slotload", 0) != want:
                        print(f"self-test FAIL: {entry} GET {label}, "
                              f"moving_only={moving_only}: expected {want} "
                              f"slotload hazards, got {found!r}", file=sys.stderr)
                        ok = False
        if (not is_collecting("js_string_compare_value")
                or is_collecting("js_string_compare")):
            print("self-test FAIL: only the raw primitive string comparison "
                  "is non-collecting; its coercing adapter must stay collecting",
                  file=sys.stderr)
            ok = False

        try:
            _scan([broken], False, "alloc")
        except MalformedIR:
            pass
        else:
            print("self-test FAIL: a function with no basic-block label must "
                  "raise MalformedIR, not parse to zero blocks and report clean",
                  file=sys.stderr)
            ok = False

        # --- the #7202 mode, both directions -------------------------------
        unrooted = os.path.join(td, "unrooted.ll")
        rooted = os.path.join(td, "rooted.ll")
        for p, text in ((unrooted, _SELFTEST_UNROOTED), (rooted, _SELFTEST_ROOTED)):
            with open(p, "w") as fh:
                fh.write(text)

        found, n_allocas = _scan_unrooted([unrooted])
        if len(found) != 1:
            print(f"self-test FAIL: unrooted-alloca fixture -> {len(found)} "
                  "violations, expected 1", file=sys.stderr)
            ok = False
        if n_allocas != 1:
            print(f"self-test FAIL: unrooted-alloca fixture -> {n_allocas} "
                  "gc-capable allocas, expected 1", file=sys.stderr)
            ok = False

        found, n_allocas = _scan_unrooted([rooted])
        if found:
            print(f"self-test FAIL: rooted control -> {len(found)} violations, "
                  "expected 0. The ONLY difference from the planted fixture is "
                  "the js_shadow_slot_bind, so a non-zero count here means the "
                  "check does not actually model the fix.", file=sys.stderr)
            ok = False
        if n_allocas != 1:
            print(f"self-test FAIL: rooted control -> {n_allocas} gc-capable "
                  "allocas, expected 1", file=sys.stderr)
            ok = False

        # #11871: provenance must survive an array element read and any number
        # of local stack-slot copies. Rooting is destination-specific: a copy
        # out of a rooted source slot still needs its own bind.
        array_slot_bound = _SELFTEST_ARRAY_READ_PREFIX.replace(
            "  store double %boxed, ptr %slot\n",
            "  store double %boxed, ptr %slot\n"
            "  call void @js_shadow_slot_bind(i32 0, ptr %slot)\n")
        array_no_window = _SELFTEST_ARRAY_READ_PREFIX.replace(
            "  call void @js_gc_loop_safepoint()\n", "")
        array_numeric_only = _SELFTEST_ARRAY_READ_PREFIX.replace(
            "  %raw = load i64, ptr %payload.ptr\n",
            "  %raw = add i64 1, 2\n")
        array_numeric_only = array_numeric_only.replace(
            "  %boxed = bitcast i64 %raw to double\n",
            "  %boxed = sitofp i64 %raw to double\n")
        array_numeric_i32 = _SELFTEST_ARRAY_READ_PREFIX.replace(
            "  %raw = load i64, ptr %payload.ptr\n",
            "  %raw.i32 = load i32, ptr %payload.ptr\n"
            "  %raw = zext i32 %raw.i32 to i64\n")
        array_numeric_i32 = array_numeric_i32.replace(
            "  %boxed = bitcast i64 %raw to double\n",
            "  %boxed = sitofp i64 %raw to double\n")
        future_heap_store = """\
define double @perry_fn_selftest__future_heap_store() {
entry.0:
  %source = alloca double
  %destination = alloca double
  store double 1.0, ptr %source
  %number = load double, ptr %source
  store double %number, ptr %destination
  call void @js_gc_loop_safepoint()
  %object = call i64 @js_object_alloc_class_inline_keys(i32 1, i32 0, i32 3, i64 0)
  %boxed = bitcast i64 %object to double
  store double %boxed, ptr %source
  %after = load double, ptr %destination
  ret double %after
}
"""
        slot_copy_bound = _SELFTEST_SLOT_COPY.replace(
            "  store double %copy1, ptr %second\n",
            "  store double %copy1, ptr %second\n"
            "  call void @js_shadow_slot_bind(i32 1, ptr %second)\n")
        slot_copy_no_window = _SELFTEST_SLOT_COPY.replace(
            "  call void @js_gc_loop_safepoint()\n", "")
        provenance_cases = (
            ("inline array element", _SELFTEST_ARRAY_READ_PREFIX, 1),
            ("array helper", _SELFTEST_ARRAY_HELPER, 1),
            ("array helper alias", _SELFTEST_ARRAY_HELPER.replace(
                "js_array_get_f64", "js_array_get_element"), 1),
            ("two-slot copy", _SELFTEST_SLOT_COPY, 1),
            ("phi/cycle copy", _SELFTEST_SLOT_PHI_CYCLE, 1),
            ("rooted source to unrooted destination", _SELFTEST_ROOTED_SOURCE_COPY, 1),
            ("array destination bound", array_slot_bound, 0),
            ("copied destination bound", slot_copy_bound, 0),
            ("fresh slot has no collection window", array_no_window, 0),
            ("copy has no collection window", slot_copy_no_window, 0),
            ("numeric array payload", array_numeric_only, 0),
            ("numeric i32 array payload", array_numeric_i32, 0),
            ("future heap store cannot taint earlier copy", future_heap_store, 0),
        )
        with tempfile.TemporaryDirectory() as provenance_td:
            for name, text, want in provenance_cases:
                filename = "11871_" + re.sub(
                    r"[^a-z0-9]+", "_", name.lower()) + ".ll"
                path = os.path.join(provenance_td, filename)
                with open(path, "w") as fh:
                    fh.write(text)
                found, _ = _scan_unrooted([path], moving_only=True)
                all_collectors, _ = _scan_unrooted([path])
                for mode, violations in (("--moving-only", found),
                                         ("all collectors", all_collectors)):
                    if len(violations) != want:
                        print(f"self-test FAIL: #11871 {name} -> "
                              f"{len(violations)} {mode} violations, "
                              f"expected {want}", file=sys.stderr)
                        ok = False
            ordinary = os.path.join(provenance_td, "11871_ordinary_collector.ll")
            with open(ordinary, "w") as fh:
                fh.write(_SELFTEST_ARRAY_HELPER.replace(
                    "@js_gc_loop_safepoint()", "@js_gc_collect()"))
            ordinary_all, _ = _scan_unrooted([ordinary])
            ordinary_moving, _ = _scan_unrooted([ordinary], moving_only=True)
            if len(ordinary_all) != 1 or ordinary_moving:
                print("self-test FAIL: #11871 ordinary-collector control -> "
                      f"{len(ordinary_all)} full / {len(ordinary_moving)} "
                      "moving-only, expected 1 / 0", file=sys.stderr)
                ok = False
        # The compact valid emitted-IR reduction above pins the array-kind
        # guard plus header-offset/element-offset address shape. Only the
        # i64 payload load is a JS-value origin; header and i32 counter loads
        # remain numeric.
        with tempfile.NamedTemporaryFile("w", suffix=".ll", delete=False) as fh:
            fh.write(_SELFTEST_ARRAY_READ_PREFIX)
            array_fixture = fh.name
        try:
            array_fn = parse_file(array_fixture)[0]
            array_defs = {ins.result: ins for b in array_fn.blocks
                          for ins in array_fn.insns[b] if ins.result}
            recognized = _array_element_loads(array_fn, array_defs)
            if recognized != {"raw"}:
                print("self-test FAIL: #11871 inline element-load recognizer "
                      f"found {sorted(recognized)!r}, expected ['raw']",
                      file=sys.stderr)
                ok = False
        finally:
            os.unlink(array_fixture)

        # #11590: the loop-carried window, both directions, under the gated
        # `--moving-only` filter (the poll is the only mover).
        lc_bad = os.path.join(td, "loop_carried_unrooted.ll")
        lc_ok = os.path.join(td, "loop_carried_rooted.ll")
        for p, text in ((lc_bad, _SELFTEST_LOOP_CARRIED),
                        (lc_ok, _SELFTEST_LOOP_ROOTED)):
            with open(p, "w") as fh:
                fh.write(text)
        found, _ = _scan_unrooted([lc_bad], moving_only=True)
        if len(found) != 1:
            print(f"self-test FAIL: loop-carried unrooted-alloca fixture "
                  f"(#11590) -> {len(found)} --moving-only violations, "
                  "expected 1. A slot stored before a loop and loaded in its "
                  "body is stale after the back-edge poll.", file=sys.stderr)
            ok = False
        found, _ = _scan_unrooted([lc_ok], moving_only=True)
        if found:
            print(f"self-test FAIL: loop-carried rooted control (#11590) -> "
                  f"{len(found)} violations, expected 0; it differs from the "
                  "planted fixture only by the bind.", file=sys.stderr)
            ok = False

        # And it must not fire on the bind-anchored fixtures, nor the reverse:
        # the two populations are disjoint by construction and a checker that
        # double-counts would make both numbers meaningless.
        # Flag correlation (the loop region's guarded base refresh): the
        # sound shape is discharged AND tallied; each one-link break is
        # reported under the gated `--moving-only` filter.
        fl_cases = (
            ("flag_refresh", _SELFTEST_FLAG_REFRESH, 0),
            ("flag_refresh_skipped", _SELFTEST_FLAG_REFRESH_SKIPPED, 1),
            ("flag_refresh_other_cell", _SELFTEST_FLAG_REFRESH_OTHER_CELL, 1),
            ("flag_refresh_not_cleared", _SELFTEST_FLAG_REFRESH_NOT_CLEARED, 1),
            ("flag_refresh_escaped", _SELFTEST_FLAG_REFRESH_ESCAPED, 1),
            ("flag_refresh_inverted", _SELFTEST_FLAG_REFRESH_INVERTED, 1),
        )
        # Volatile accesses do not expose a local flag's address. Apply
        # the same safe, sabotaged and fail-closed controls to production's
        # volatile spelling, including the derived base's stores and loads.
        fl_cases += tuple(
            ("volatile_" + name,
             text.replace("store ", "store volatile ").replace("= load ", "= load volatile "),
             want)
            for name, text, want in fl_cases
        )
        for name, text, want in fl_cases:
            fp = os.path.join(td, name + ".ll")
            with open(fp, "w") as fh:
                fh.write(text)
            dis = []
            found, _ = _scan_unrooted([fp], moving_only=True, discharged=dis)
            if len(found) != want:
                print(f"self-test FAIL: {name} -> {len(found)} --moving-only "
                      f"violations, expected {want}. "
                      + ("The refresh is on every flag-consistent path to the "
                         "load; the flag correlation must discharge it."
                         if want == 0 else
                         "One link of the guarded refresh is broken; the "
                         "stale base IS reachable and must be reported."),
                      file=sys.stderr)
                ok = False
            if want == 0 and len(dis) != 1:
                print(f"self-test FAIL: {name} -> {len(dis)} discharged sites, "
                      "expected 1: a discharge must be tallied, never silent.",
                      file=sys.stderr)
                ok = False
            if want == 0:
                # The same shape with the flag search unable to finish fails
                # closed (budget exceeded = reported).
                saved = globals()["FLAG_SEARCH_BUDGET"]
                try:
                    globals()["FLAG_SEARCH_BUDGET"] = 1
                    found, _ = _scan_unrooted([fp], moving_only=True)
                finally:
                    globals()["FLAG_SEARCH_BUDGET"] = saved
                if len(found) != 1:
                    print(f"self-test FAIL: {name} with a 1-step flag-search "
                          f"budget -> {len(found)} violations, expected 1: an "
                          "unfinished search must fail closed.",
                          file=sys.stderr)
                    ok = False

        found, _ = _scan_unrooted([planted])
        if found:
            print(f"self-test FAIL: the bind-anchored planted fixture has a "
                  f"bind for every alloca, so the unrooted check must report 0, "
                  f"got {len(found)}", file=sys.stderr)
            ok = False

        # --- movability vs rewritability (#7210) -----------------------------
        #
        # An exemption is a suppression, so it gets the strictest treatment in
        # the file: it must FIRE, be exactly REVERSIBLE by its knob, avoid a
        # genuine nursery hazard of the same shape, and retain its source-tree
        # premises. The former class-keys fixture now asserts the opposite:
        # default old-page relocation makes a bare copy reportable.
        ck = os.path.join(td, "exempt_class_keys.ll")
        bx = os.path.join(td, "exempt_box.ll")
        nz = os.path.join(td, "nursery_hazard.ll")
        for p, text in ((ck, _SELFTEST_EXEMPT_CLASS_KEYS),
                        (bx, _SELFTEST_EXEMPT_BOX),
                        (nz, _SELFTEST_NURSERY_HAZARD)):
            with open(p, "w") as fh:
                fh.write(text)

        for opts in ({}, {"moving_only": True}, {"assume_boxes_in_gc_heap": True}):
            found, n_allocas = _scan_unrooted([bx], **opts)
            if len(found) != 1 or n_allocas != 1:
                print("self-test FAIL: a GC box in an unrooted alloca must "
                      "be reported, including by default", file=sys.stderr)
                ok = False

        found, n_allocas = _scan_unrooted([ck], moving_only=True)
        if len(found) != 1 or n_allocas != 1:
            print("self-test FAIL: a bare class-keys cache must be a moving "
                  f"hazard with old-page relocation enabled (got {len(found)} "
                  f"report(s), {n_allocas} alloca(s)).",
                  file=sys.stderr)
            ok = False

        # ★ The planted genuine hazard. Structurally identical to the
        # class-keys fixture — same slot type, same load below the same call,
        # same consumer — differing only in the ALLOCATOR.
        found, n_allocas = _scan_unrooted([nz])
        if len(found) != 1:
            print(f"self-test FAIL: a NURSERY-allocated keys array in an "
                  f"unrooted alloca across a collection point must still be "
                  f"reported, got {len(found)}. The exemptions have started "
                  "suppressing by code shape rather than by allocator.",
                  file=sys.stderr)
            ok = False
        if ok and found and not found[0][1].moving:
            print("self-test FAIL: the planted nursery hazard must classify "
                  "as MOVING, or --moving-only would drop it and the "
                  "acceptance proof would be vacuous", file=sys.stderr)
            ok = False
        found, _ = _scan_unrooted([nz], assume_boxes_in_gc_heap=True)
        if len(found) != 1:
            print("self-test FAIL: the planted nursery hazard must be reported "
                  "under the exemption knob too — knobs only ever widen",
                  file=sys.stderr)
            ok = False
        found, _ = _scan_unrooted([nz], moving_only=True)
        if len(found) != 1:
            print("self-test FAIL: the planted nursery hazard must survive "
                  "--moving-only. If it does not, '--unrooted-allocas "
                  "--moving-only reaches 0' would be a statement about the "
                  "filter rather than about the corpus.", file=sys.stderr)
            ok = False

        # One slot, exempt store first, real store second. The tally must not
        # end the search for the alloca.
        mixed = os.path.join(td, "exempt_then_hazard.ll")
        with open(mixed, "w") as fh:
            fh.write(_SELFTEST_EXEMPT_THEN_HAZARD)
        found, _ = _scan_unrooted([mixed], moving_only=True)
        if len(found) != 1:
            print("self-test FAIL: an alloca written from an exempt source AND "
                  f"from a nursery allocator must still be reported (got "
                  f"{len(found)}). Tallying the exemption must not consume the "
                  "alloca's report.", file=sys.stderr)
            ok = False

        # Every exemption must be reachable through its knob, or it is a dead
        # switch. Asserted structurally rather than per-entry so a new
        # exemption cannot be added without one.
        knobs = {"assume_boxes_in_gc_heap"}
        for src in IMMOVABLE_SOURCES:
            if src.knob not in knobs:
                print(f"self-test FAIL: exemption {src.key!r} declares knob "
                      f"{src.knob!r}, which classify_heap_source does not "
                      "read. An exemption with no off-switch cannot be "
                      "re-checked.", file=sys.stderr)
                ok = False
            if not src.probes:
                print(f"self-test FAIL: exemption {src.key!r} has no premise "
                      "probes, so --audit-immovable-sources cannot tell "
                      "whether it is still true", file=sys.stderr)
                ok = False
            if not (src.not_movable_because and src.not_reclaimable_because
                    and src.becomes_real_when):
                print(f"self-test FAIL: exemption {src.key!r} must state why "
                      "the object cannot MOVE, why it cannot be RECLAIMED, "
                      "and when that stops being true. Suppressing one of the "
                      "two hazards is not an exemption.", file=sys.stderr)
                ok = False
        # ---- the allowlist must not be able to absorb a new violation ------
        #
        # These arms exist because the allowlist is the only component whose
        # job is to stop the gate failing. Every one of them is a way it could
        # quietly become a blanket suppression.
        planted_hits, _ = _scan([planted], False, "alloc")
        fps = sorted({v.fingerprint for v in planted_hits})
        if len(fps) != 2:
            print(f"self-test FAIL: planted fixture -> {len(fps)} distinct "
                  "fingerprints, expected 2 (the two functions differ, so the "
                  "fingerprint must distinguish them)", file=sys.stderr)
            ok = False

        def _write_allowlist(entries):
            p = os.path.join(td, "allow.json")
            with open(p, "w") as fh:
                json.dump({"entries": entries}, fh)
            return p

        good_reason = ("tracked in the issue above; the receiver is rooted by "
                       "the caller one frame up, verified by hand")

        if len(fps) == 2:
            # 1. Full coverage suppresses.
            al = load_allowlist(_write_allowlist([
                {"fingerprint": fp, "issue": "#0000",
                 "justification": good_reason} for fp in fps]))
            _sup, rem = apply_allowlist(planted_hits, al)
            if rem or stale_entries(al):
                print("self-test FAIL: an allowlist naming every planted "
                      "fingerprint should suppress all of them and go stale on "
                      "none", file=sys.stderr)
                ok = False

            # 2. Partial coverage still fails -- the uncovered one is "new".
            al = load_allowlist(_write_allowlist([
                {"fingerprint": fps[0], "issue": "#0000",
                 "justification": good_reason}]))
            _sup, rem = apply_allowlist(planted_hits, al)
            if len(rem) != 1:
                print(f"self-test FAIL: one entry covering one of two "
                      f"violations left {len(rem)} unallowed, expected 1. An "
                      "allowlist that suppresses a violation it does not name "
                      "is a blanket suppression.", file=sys.stderr)
                ok = False

            # 3. `count` is a quota, not a licence for the shape. Feed the same
            #    violation twice against a count of 1 and the second must
            #    survive -- this is the "new violation while the total is
            #    unchanged" case that a numeric threshold cannot see.
            al = load_allowlist(_write_allowlist([
                {"fingerprint": fps[0], "issue": "#0000", "count": 1,
                 "justification": good_reason}]))
            same = [v for v in planted_hits if v.fingerprint == fps[0]]
            _sup, rem = apply_allowlist(same + same, al)
            if len(rem) != 1:
                print(f"self-test FAIL: count=1 against two hits of the same "
                      f"fingerprint left {len(rem)} unallowed, expected 1",
                      file=sys.stderr)
                ok = False

            # 4. An entry that matches nothing is an error, so a fixed bug's
            #    tombstone cannot linger and widen coverage later.
            al = load_allowlist(_write_allowlist([
                {"fingerprint": "nosuch::nosuch::js_object_alloc->js_x",
                 "issue": "#0000", "justification": good_reason}]))
            apply_allowlist(planted_hits, al)
            if not stale_entries(al):
                print("self-test FAIL: an allowlist entry matching nothing must "
                      "be reported stale", file=sys.stderr)
                ok = False

        # 5. Under-documented and malformed entries are refused outright.
        for bad, why in (
            ([{"fingerprint": "a::b::c->d", "issue": "#1",
               "justification": "known"}], "a too-short justification"),
            ([{"fingerprint": "a::b::c->d", "justification": good_reason}],
             "a missing issue"),
            ([{"fingerprint": "a::b::c->d", "issue": "#1", "count": 0,
               "justification": good_reason}], "count=0"),
            ([{"fingerprint": "a::b::c->d", "issue": "#1",
               "justification": good_reason},
              {"fingerprint": "a::b::c->d", "issue": "#2",
               "justification": good_reason}], "a duplicate fingerprint"),
        ):
            try:
                load_allowlist(_write_allowlist(bad))
            except AllowlistError:
                pass
            else:
                print(f"self-test FAIL: {why} must be rejected", file=sys.stderr)
                ok = False

        # ---- the corpus mutator must be able to manufacture a violation ----
        # (proves seeded_violation_test's machinery works even before it is
        #  pointed at real IR, so a CI run that finds no sites is a real signal
        #  about the IR rather than a broken mutator.)
        with open(clean, "r") as fh:
            clean_lines = fh.read().splitlines()
        sites = list(_seed_sites(clean_lines))
        if not sites:
            print("self-test FAIL: the mutator found no seed site in the clean "
                  "fixture, which is a rooted alloc followed by a collecting "
                  "call — the exact shape it exists to find", file=sys.stderr)
            ok = False
        else:
            mutant = os.path.join(td, "mutant.ll")
            with open(mutant, "w") as fh:
                fh.write("\n".join(_mutate(clean_lines, sites[0])) + "\n")
            got, _ = _scan([mutant], False, "alloc")
            if not got:
                print("self-test FAIL: splicing a collecting call above the "
                      "root store in the CLEAN fixture must produce a "
                      "violation; the mutator or the checker is broken",
                      file=sys.stderr)
                ok = False

    # ★ The NATIVE lowering's half. Kept in its own function purely for size;
    # it runs unconditionally, because a `--self-test` that covered only the
    # lowering that no longer ships would be the same false comfort the corpus
    # script spent a paragraph apologising for.
    if not statepoint_self_test():
        ok = False

    if not poll_reach_self_test():
        ok = False

    if not nm_parse_self_test():
        ok = False

    print("self-test OK" if ok else "self-test FAILED")
    return 0 if ok else 1


# #11496: `--verify-symbols` read zero symbols on every Linux host because it
# matched only Mach-O's `_js_` spelling. Both object-format spellings, and a
# `U` reference that must NOT count as a definition, are planted here.
_NM_POSIX_FIXTURE = """\
libperry_runtime.a[a.o]:
js_elf_defined T 0000000000000010 0000000000000008
js_elf_referenced U
_js_macho_defined T 0000000000000020 0000000000000004
_js_macho_referenced U
js_elf_data D 0000000000000030 0000000000000008
not_js_symbol T 0000000000000040 0000000000000004
"""


def nm_parse_self_test():
    got = parse_nm_posix(_NM_POSIX_FIXTURE)
    want = {"js_elf_defined", "js_macho_defined", "js_elf_data"}
    if got != want:
        print(f"self-test FAIL: parse_nm_posix read {sorted(got)}, expected "
              f"{sorted(want)} (ELF names carry no `_` prefix; `U` is a "
              "reference, not a definition)", file=sys.stderr)
        return False
    # More than the combined floor in one archive must not hide a second
    # unreadable/empty archive, even when nm emits partial stdout before failing.
    from unittest.mock import patch
    from types import SimpleNamespace
    runtime = "".join(f"js_runtime_{i} T 0 1\n" for i in range(550))
    for result in (SimpleNamespace(returncode=1, stdout="js_partial T 0 1\n",
                                   stderr="bad bitcode"),
                   SimpleNamespace(returncode=0, stdout="", stderr=""),
                   OSError("reader unavailable")):
        with patch.object(subprocess, "run", side_effect=[
                SimpleNamespace(returncode=0, stdout=runtime, stderr=""), result]):
            symbols, reader, _ = nm_exported_symbols(["runtime.a", "stdlib.a"],
                                                    readers=["partial-nm"])
        if symbols or reader is not None:
            print("self-test FAIL: partial archive read was accepted", file=sys.stderr)
            return False
    # A complete later reader must still work, and include BOTH archives.
    with patch.object(subprocess, "run", side_effect=[
            SimpleNamespace(returncode=0, stdout=runtime, stderr=""),
            SimpleNamespace(returncode=0, stdout="", stderr=""),
            SimpleNamespace(returncode=0, stdout=runtime, stderr=""),
            SimpleNamespace(returncode=0, stdout="js_stdlib T 0 1\n", stderr="")]):
        symbols, reader, _ = nm_exported_symbols(["runtime.a", "stdlib.a"],
                                                readers=["partial-nm", "complete-nm"])
    if reader != "complete-nm" or len(symbols) != 551 or "js_stdlib" not in symbols:
        print("self-test FAIL: complete fallback reader lost an archive", file=sys.stderr)
        return False
    return True


# The `--audit-poll-reach` half of `--self-test`. Planted, not merely
# exercised: the audit is green on the real runtime today, so a run over the
# real runtime proves only that nothing is currently wrong — the same vacuous
# green the whole #7616 family is about. These fixtures make it report.
_POLL_REACH_FIXTURE = {
    # direct: an ALLOC_RE symbol calling a poll-capable one.
    "js_widget_new": ["{ let x = js_object_get_field_by_name(o, k); x }"],
    # transitive: reaches it only through the direct one above.
    "js_widget_new_from_value": ["{ js_widget_new(v) }"],
    # two hops through a NON-ALLOC_RE intermediate, which is the shape a
    # one-hop audit misses entirely.
    "js_gadget_create": ["{ js_helper_that_coerces(v) }"],
    "js_helper_that_coerces": ["{ js_string_coerce(v) }"],
    # #7872's exact edge: the allocating concat wrapper reaches coercion via
    # a non-ALLOC_RE arithmetic helper. Keeping the production names here
    # proves the audit can still expose this two-hop disagreement.
    "js_string_concat_box": ["{ js_dynamic_string_or_number_add(l, r) }"],
    "js_dynamic_string_or_number_add": ["{ js_number_coerce(v) }"],
    # a name that appears ONLY in a comment and a string literal. Reported
    # would mean `_strip_noncode` has stopped working and the audit is
    # extracting premises from prose.
    # Both spellings carry a full CALL, parentheses and all, because
    # `_RUNTIME_CALL_RE` needs the paren -- a decoy that only names the symbol
    # is caught by the regex rather than by the stripper, and the arm would
    # pass with `_strip_noncode` deleted (measured: it did).
    "js_decoy_new": ['{ // was js_string_coerce(v) before #0000\n'
                     '  panic!("js_string_coerce(v) is not called here") }'],
    # not matched by ALLOC_RE, so out of scope however poll-capable it is.
    "js_something_unrelated": ["{ js_string_coerce(v) }"],
}


def poll_reach_self_test():
    ok = True
    with tempfile.TemporaryDirectory() as native:
        with open(os.path.join(native, 'exports.c'), 'w') as output:
            output.write('''
void js_c_leaf(void) { const char *s = "js_string_coerce(v)"; }
void js_c_new(int value) { js_c_bridge(value); }
int js_c_bridge(int value) { return js_string_coerce(value); }
int js_c_bridge(int value) { return js_number_coerce(value); }
void js_c_prototype(void);
// void js_c_comment(void) { js_string_coerce(value); }
const char *decoy = "void js_c_string(void) { js_string_coerce(value); }";
''')
        roots = (native,)
        names = runtime_symbols(roots)
        bodies = runtime_symbol_bodies(roots)
        reaching = poll_reaching_runtime_symbols(runtime_direct_callees(bodies),
                                                  {'js_string_coerce', 'js_number_coerce'})
        if (names != {'js_c_leaf', 'js_c_new', 'js_c_bridge'}
                or len(bodies.get('js_c_bridge', [])) != 2
                or reaching != {'js_c_new', 'js_c_bridge'}):
            print('self-test FAIL: native C export/body/call population', file=sys.stderr)
            ok = False
    with tempfile.TemporaryDirectory() as native:
        Path(native, "exports.rs").write_text("""
kind_export! {
    Family, fn js_macro_new(v: f64) -> f64 { js_string_coerce(v) }
}
kind_export! { Family, fn js_macro_leaf(v: f64) -> f64 { v } }
fn local() {
    kind_export! { Family, fn js_not_an_item(v: f64) -> f64 { v } }
}
// kind_export! { Family, fn js_prose_new(v: f64) -> f64 { v } }
const DECOY: &str = "kind_export! { Family, fn js_text_new(v: f64) -> f64 { v } }";
""")
        roots = (native,)
        names = runtime_symbols(roots)
        bodies = runtime_symbol_bodies(roots)
        reaching = poll_reaching_runtime_symbols(runtime_direct_callees(bodies),
                                                  {"js_string_coerce"})
        indented = [(macro, sym) for _, _, macro, sym in indented_macro_exports(roots)]
        if (names != {"js_macro_new", "js_macro_leaf"}
                or reaching != {"js_macro_new"}
                or indented != [("kind_export", "js_not_an_item")]):
            print("self-test FAIL: macro fn declaration/body population",
                  file=sys.stderr)
            ok = False
    with tempfile.TemporaryDirectory() as native:
        Path(native, "exports.rs").write_text("""
macro_rules! paired_exports {
    ($checked:ident / $body:ident = $value:expr) => {
        pub extern "C" fn $checked(v: f64) -> f64 { js_number_coerce(v) }
        pub extern "C" fn $body(v: f64) -> f64 { v }
    };
}
paired_exports! {
    js_pair_new / js_pair_direct = 0;
    // js_comment_new / js_comment_direct = 0;
}
paired_exports! { js_inline_new / js_inline_direct = 0; }
fn local() {
    paired_exports! { js_not_item_new / js_not_item_direct = 0; }
}
const DECOY: &str = "paired_exports! { js_text_new / js_text_direct = 0; }";
""")
        roots = (native,)
        names = runtime_symbols(roots)
        reaching = poll_reaching_runtime_symbols(
            runtime_direct_callees(runtime_symbol_bodies(roots)), {"js_number_coerce"})
        expected = {"js_pair_new", "js_pair_direct", "js_inline_new", "js_inline_direct"}
        indented = {sym for _, _, _, sym in indented_macro_exports(roots)}
        if (names != expected or reaching != expected
                or indented != {"js_not_item_new", "js_not_item_direct"}):
            print("self-test FAIL: paired macro export/body population", file=sys.stderr)
            ok = False
    poll = {"js_object_get_field_by_name", "js_string_coerce",
            "js_number_coerce"}
    # Through the SAME stripper `runtime_symbol_bodies` applies, so the decoy
    # arm below tests the real pipeline rather than a hand-cleaned copy of it.
    fixture = {sym: [_strip_noncode(b) for b in bodies]
               for sym, bodies in _POLL_REACH_FIXTURE.items()}
    gaps = dict(poll_reach_gaps(fixture, poll))
    want = {"js_widget_new", "js_widget_new_from_value", "js_gadget_create",
            "js_string_concat_box"}
    if set(gaps) != want:
        print("self-test FAIL: --audit-poll-reach over the planted fixture -> "
              f"{sorted(gaps)}, expected {sorted(want)}", file=sys.stderr)
        ok = False
    # The control: listing them clears the report, so the audit is answering
    # the question it claims and not just enumerating ALLOC_RE.
    cleared = poll_reach_gaps(fixture, poll | want)
    if cleared:
        print("self-test FAIL: adding the planted names to POLL_CAPABLE_RUNTIME "
              f"must clear the report; still reports {[g[0] for g in cleared]}",
              file=sys.stderr)
        ok = False
    # Non-vacuity: a scan that found nothing must be an ERROR, not a clean
    # verdict. Both floors, because they fail for different reasons.
    # stderr is swallowed for the two floor probes: they are SUPPOSED to print
    # their error, and letting it through would make a passing self-test look
    # like a failing one.
    with contextlib.redirect_stderr(io.StringIO()):
        empty_scan_rc = audit_poll_reach(roots=("no-such-directory",))
    if empty_scan_rc != 2:
        print("self-test FAIL: --audit-poll-reach over an empty symbol scan "
              "must be an error, not a pass", file=sys.stderr)
        ok = False
    # `_balanced_body` returning nothing is the OTHER way this audit can
    # measure itself: plenty of symbols are found, every body is empty, and the
    # verdict is a serene zero over zero call edges. That is the floor the
    # second guard exists for, and it needs its own fixture because the first
    # guard would already be satisfied.
    empty_bodies = {f"js_symbol_{i}": ["{}"] for i in range(600)}
    with contextlib.redirect_stderr(io.StringIO()):
        empty_bodies_rc = audit_poll_reach(bodies=empty_bodies)
    if empty_bodies_rc != 2:
        print("self-test FAIL: --audit-poll-reach over 600 symbols with EMPTY "
              "bodies must be an error -- zero call edges means the body "
              "extractor is broken, not that the lists agree", file=sys.stderr)
        ok = False
    # `_NON_DEFINING_MACROS` is an allowlist, so it can go vacuous: if the one
    # occurrence it suppresses is renamed away, the arm keeps "passing" while
    # suppressing nothing -- the same shape as the scanner bug this audit was
    # added for. Assert it is load-bearing by re-running the scan with the
    # allowlist emptied and requiring that it then reports something.
    global _NON_DEFINING_MACROS
    real_allowlist = _NON_DEFINING_MACROS
    try:
        _NON_DEFINING_MACROS = frozenset()
        suppressed = indented_macro_exports()
    finally:
        _NON_DEFINING_MACROS = real_allowlist
    if not suppressed:
        print("self-test FAIL: emptying _NON_DEFINING_MACROS changed nothing, "
              "so the allowlist suppresses no real occurrence and its arm is "
              "vacuous. Either the fixture it covers "
              "(`assert_eq!(js_thread, ..)`) was renamed away, or the scan is "
              "not reaching the crates.", file=sys.stderr)
        ok = False
    # The other direction, which is the one that matters for safety: a macro
    # nobody listed must read as DEFINING and therefore fail, never be skipped.
    unknown = _INDENTED_MACRO_RE.match(
        "    some_unlisted_macro!(js_planted_export, false);")
    if not unknown or unknown.group(1) in _NON_DEFINING_MACROS:
        print("self-test FAIL: an indented invocation of an UNLISTED macro "
              "naming a js_* symbol must be recognised as a hit. If it is not, "
              "a new export macro is skipped in silence.", file=sys.stderr)
        ok = False
    return ok


def main():
    ap = argparse.ArgumentParser(
        description=__doc__.splitlines()[0],
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    ap.add_argument("paths", nargs="*", help=".ll files or directories to scan")
    ap.add_argument("--moving-only", action="store_true",
                    help="keep only violations whose window reaches a moving minor")
    ap.add_argument("--any-def", action="store_true",
                    help="anchor on any call result, not just allocation intrinsics")
    ap.add_argument("-v", "--verbose", action="store_true")
    ap.add_argument("--self-test", action="store_true",
                    help="run the built-in planted/clean fixtures and exit")
    ap.add_argument("--stale-registers", action="store_true",
                    help="check the general stale-register invariant instead of "
                         "the bind-anchored one: report every register holding a "
                         "GC value that is USED below a collection point without "
                         "being re-read from a root (#7154). Diagnostic: this "
                         "mode exits 0 and reports counts unless --max-stale "
                         "gives it a budget")
    ap.add_argument("--fatal-sinks", action="store_true",
                    help="with --stale-registers, keep only uses that "
                         "DEREFERENCE the stale value (a call receiver/callee), "
                         "where a relocation is fatal rather than merely wrong")
    ap.add_argument("--max-stale", type=int, default=None, metavar="N",
                    help="with --stale-registers, exit 1 when more than N uses "
                         "are reported. Without it the mode is a ranked lead "
                         "list, not a pass/fail number, so it exits 0.")
    ap.add_argument("--min-files", type=int, default=1, metavar="N",
                    help="fail unless at least N .ll files were scanned (default 1)")
    ap.add_argument("--min-binds", type=int, default=1, metavar="N",
                    help="fail unless at least N root stores were seen (default 1). "
                         "A clean verdict over zero root stores proves nothing.")
    ap.add_argument("--unrooted-allocas", action="store_true",
                    help="check the #7202 shape instead: a plain alloca that "
                         "holds a heap value across a collecting call and is "
                         "loaded below it, with no js_shadow_slot_bind anywhere. "
                         "Disjoint from the bind-anchored check by construction.")
    ap.add_argument("--min-funcs", type=int, default=1, metavar="N",
                    help="fail unless at least N functions were checked (default 1). "
                         "Files and binds can both look healthy while the corpus "
                         "is one module deep; this asserts breadth.")
    ap.add_argument("--allowlist", metavar="PATH",
                    help="JSON file of known-remaining violations, one entry each "
                         "with an issue and a written justification. An entry that "
                         "matches nothing is an error, and an entry suppresses at "
                         "most its `count` hits -- so a NEW violation fails even "
                         "when the total is below some previous number.")
    ap.add_argument("--seeded-violations", type=int, default=0, metavar="N",
                    help="after checking, plant N synthetic violations into the "
                         "real corpus IR and require every one to be reported. "
                         "Proves the checker can still fail against the IR perry "
                         "actually emits, not just against frozen fixtures.")
    ap.add_argument("--audit-alloc-re", action="store_true",
                    help="check every ALLOC_RE alternative against the runtime's "
                         "real `extern \"C\" fn js_*` symbols and fail on any "
                         "that matches nothing. A dead alternative reads as "
                         "coverage and is not -- nine of them have shipped in "
                         "this pattern across two rounds. Takes no corpus.")
    ap.add_argument("--audit-poll-capable", action="store_true",
                    help="check every POLL_CAPABLE_RUNTIME entry against the "
                         "runtime's real `extern \"C\" fn js_*` symbols and "
                         "fail on any that names nothing. This set decides the "
                         "MOVING classification the --moving-only gate runs on, "
                         "so a phantom entry is a hole the gate cannot fail "
                         "through -- ten of twenty-eight were phantoms when "
                         "this was added. Takes no corpus.")
    ap.add_argument("--audit-macro-item-position", action="store_true",
                    help="build-free companion to --verify-symbols, for a "
                         "REQUIRED context: fail on a macro invocation naming a "
                         "`js_*` symbol at an indent. Macro-defined exports are "
                         "recognised by column-0 item position, so an indented "
                         "one (an export macro wrapped in an inline `mod`, say) "
                         "would be invisible to every audit here. Takes no "
                         "corpus and needs no build.")
    ap.add_argument("--verify-symbols", nargs="+", metavar="ARCHIVE",
                    help="cross-check `runtime_symbols()` against `llvm-nm`/`nm` on "
                         "one or more built archives (libperry_runtime.a, "
                         "libperry_stdlib.a). The scanner is a REGEX and the "
                         "tree keeps growing macro families that define "
                         "exports; this is how the next one fails loudly "
                         "instead of silently dropping symbols the way the "
                         "macro shapes did. nm is a LOWER bound -- an archive "
                         "built for one target omits the other targets' cfgs "
                         "-- so the assertion is nm <= scanner, and a symbol "
                         "nm defines that the scanner cannot see is the error.")
    ap.add_argument("--audit-poll-reach", action="store_true",
                    help="the third audit, and the one the other two cannot "
                         "do: fail on a symbol ALLOC_RE matches whose runtime "
                         "body CALLS a POLL_CAPABLE_RUNTIME symbol while not "
                         "being in that set itself. The other two look for a "
                         "name with no referent; this looks for a referent "
                         "with no name, which is the direction #7616/#7453 "
                         "came from. Takes no corpus.")
    ap.add_argument("--audit-immovable-sources", action="store_true",
                    help="re-check the PREMISES of every --unrooted-allocas "
                         "exemption against the runtime source (#7210). An "
                         "exemption whose premise has "
                         "quietly lapsed reads as a triaged false positive and "
                         "is a live hazard. Takes no corpus.")
    ap.add_argument("--statepoints", action="store_true",
                    help="check the NATIVE (RS4GC) root lowering instead: "
                         "report every register naming a GC object that is USED "
                         "below a `gc.statepoint` without being the relocated "
                         "value (#7663). Needs IR after the RS4GC "
                         "rewrite; the "
                         "shadow corpus has no statepoints and is refused.")
    ap.add_argument("--min-statepoints", type=int, default=1, metavar="N",
                    help="with --statepoints, fail unless at least N safepoints "
                         "were parsed. Zero is the shadow corpus, or a build "
                         "that stopped marking functions gc \"statepoint-example\".")
    ap.add_argument("--min-live-bundles", type=int, default=1, metavar="N",
                    help="with --statepoints, fail unless at least N safepoints "
                         "carried a NON-EMPTY \"gc-live\" bundle. Safepoints "
                         "that record nothing are what an unrooted build looks "
                         "like, so a floor on safepoints alone is not a floor "
                         "on roots.")
    ap.add_argument("--min-relocates", type=int, default=1, metavar="N",
                    help="with --statepoints, fail unless at least N "
                         "`gc.relocate` calls were parsed. This is the one that "
                         "fails if the corpus was copied through un-rewritten.")
    ap.add_argument("--max-unrooted", type=int, default=0, metavar="N",
                    help="with --statepoints, tolerate at most N `unrooted` "
                         "hits (default 0). A BUDGET rather than an allowlist "
                         "because the residual is a population under triage, "
                         "not a list of adjudicated sites -- the same call "
                         "--max-stale makes. It can only be lowered.")
    ap.add_argument("--assume-boxes-in-gc-heap", action="store_true",
                    help="compatibility flag; boxes are always treated as GC-heap objects.")
    ns = ap.parse_args()

    # Standalone static audits: they read the crates, not an IR corpus, so they
    # are checked before the corpus arguments are.
    if ns.audit_alloc_re:
        return audit_alloc_re()
    if ns.audit_macro_item_position:
        return audit_macro_item_position()
    if ns.verify_symbols:
        return verify_symbols_against_archives(ns.verify_symbols)
    if ns.audit_poll_capable:
        return audit_poll_capable()
    if ns.audit_poll_reach:
        return audit_poll_reach()
    if ns.audit_immovable_sources:
        return audit_immovable_sources()

    # A knob that is silently ignored is a disarmed knob: `--max-stale 0`
    # without `--stale-registers` would run the bind-anchored check and look
    # like it enforced a budget, and `--fatal-sinks` alone would look like it
    # narrowed a report it never reached. Refuse instead (argparse exits 2).
    if ns.max_stale is not None and not (ns.stale_registers or ns.statepoints):
        ap.error("--max-stale requires --stale-registers or --statepoints")
    if ns.fatal_sinks and not ns.stale_registers:
        ap.error("--fatal-sinks requires --stale-registers")
    # Same disarmed-knob rule as everything else here: a mode flag that is
    # accepted and ignored reads as a check that ran.
    if ns.statepoints and (ns.stale_registers or ns.unrooted_allocas
                           or ns.any_def):
        ap.error("--statepoints reads a different lowering from "
                 "--stale-registers / --unrooted-allocas / --any-def; run one "
                 "at a time, over the corpus that lowering emits")
    for flag, val in (("--min-statepoints", ns.min_statepoints != 1),
                      ("--min-live-bundles", ns.min_live_bundles != 1),
                      ("--min-relocates", ns.min_relocates != 1),
                      ("--max-unrooted", ns.max_unrooted != 0)):
        if val and not ns.statepoints:
            ap.error(f"{flag} requires --statepoints")
    # Same rule read the other way. `--any-def` only selects the bind-anchored
    # check's ANCHOR (`anchor = "any" if ns.any_def else "alloc"`, below), and
    # the stale-register path never consults it -- it anchors on every
    # heap-value source by construction, so there is no narrower or wider
    # setting for it to pick. Passing both reads like "widen the stale scan"
    # and does nothing at all.
    if ns.any_def and ns.stale_registers:
        ap.error("--any-def has no effect with --stale-registers "
                 "(the stale scan already anchors on every heap-value source)")
    # Same rule: --stale-registers returns before the --unrooted-allocas block,
    # so passing both would run the stale scan and silently skip the alloca one
    # while the command line claims both.
    if ns.stale_registers and ns.unrooted_allocas:
        ap.error("--stale-registers and --unrooted-allocas are separate "
                 "passes; run them one at a time")
    # Same disarmed-knob rule, and this one has been live for a while: only the
    # bind-anchored and statepoint paths have a seeder, so `--seeded-violations`
    # on either of the other two modes reads as "prove this can still fail" and
    # does nothing at all.
    if ns.seeded_violations and (ns.stale_registers or ns.unrooted_allocas):
        ap.error("--seeded-violations has no seeder for --stale-registers or "
                 "--unrooted-allocas; it is honoured by the bind-anchored "
                 "default and by --statepoints only")
    # Same disarmed-knob rule. The exemptions live in the unrooted-alloca pass
    # only, so the assumption knob on any other pass would read like a
    # widening and do nothing at all.
    for flag, val in (("--assume-boxes-in-gc-heap", ns.assume_boxes_in_gc_heap),):
        if val and not (ns.unrooted_allocas or ns.statepoints):
            ap.error(f"{flag} requires --unrooted-allocas or --statepoints "
                     "(they are the passes that carry the exemptions)")

    if ns.self_test:
        return self_test()

    allowlist = {}
    if ns.allowlist:
        try:
            allowlist = load_allowlist(ns.allowlist)
        except AllowlistError as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 2

    moving_only = ns.moving_only
    anchor = "any" if ns.any_def else "alloc"
    verbose = ns.verbose
    paths = []
    for a in ns.paths:
        if os.path.isdir(a):
            for root, _dirs, files in os.walk(a):
                for fn in files:
                    if fn.endswith(".ll"):
                        paths.append(os.path.join(root, fn))
        elif os.path.isfile(a):
            paths.append(a)
        else:
            print(f"error: no such file or directory: {a}", file=sys.stderr)
            return 2

    # An empty corpus is a misconfigured run, never a pass. `--trace llvm`
    # silently produces nothing for a failed compile, and `PERRY_SAVE_LL` is not
    # written for modules that codegen splits into units, so "the directory is
    # empty" is a routine outcome rather than an exotic one.
    if len(paths) < ns.min_files:
        print(f"error: scanned {len(paths)} .ll file(s), need at least "
              f"{ns.min_files}. Nothing was checked.", file=sys.stderr)
        return 2

    parsed = []
    for p in sorted(paths):
        parsed.append((os.path.basename(p), parse_file(p)))
    poll_reaching, _known = compute_poll_reaching(
        [f for _m, fs in parsed for f in fs])
    n_binds = sum(
        1
        for _m, fs in parsed
        for f in fs
        for b in f.blocks
        for ins in f.insns[b]
        if BIND_RE.search(ins.text)
    )

    # `--min-funcs` is a corpus-BREADTH floor that belongs to every mode, so it
    # is computed HERE, above the mode branches, and not below them.
    #
    # It used to be computed below. `--stale-registers` and `--unrooted-allocas`
    # both return before that point, so `--stale-registers --min-funcs 1200` ran
    # to a verdict over a two-function corpus and exited 0 -- a documented
    # liveness control silently disarmed by a mode flag, in the very script whose
    # job is to catch gates that cannot fail. Reproduced on the self-test
    # fixture (2 functions): stale mode and alloca mode both exited 0 at
    # `--min-funcs 50` while the default bind-anchored mode correctly exited 2.
    # Both modes consult it before returning now, and `self_test()` carries a
    # failing and a passing arm for each so it cannot regress silently.
    n_funcs = sum(len(fs) for _m, fs in parsed)

    def funcs_floor_violated():
        if n_funcs >= ns.min_funcs:
            return False
        print(f"error: checked {n_funcs} function(s), need at least "
              f"{ns.min_funcs}. The corpus compiled but is too thin to have "
              "exercised the lowerings this invariant runs through.",
              file=sys.stderr)
        return True

    if ns.statepoints:
        n_sp, n_live, n_reloc, n_roots, unreadable = \
            statepoint_corpus_stats(parsed)
        print(f"=== checked {n_funcs} functions / {len(parsed)} modules "
              f"({len(paths)} .ll files)")
        print(f"=== safepoints: {n_sp}   with a live bundle: {n_live}   "
              f"relocates: {n_reloc}   (safepoint, root) pairs: {n_roots}")
        if unreadable:
            print(f"error: {len(unreadable)} \"gc-live\" bundle operand(s) whose "
                  "definition AS1_DEF_RE does not recognise as `ptr "
                  "addrspace(1)`, e.g. "
                  f"{sorted(unreadable)[:5]}. The tracked/untracked predicate "
                  "is narrower than the IR, which turns correctly relocated "
                  "code into reported hazards. Widen AS1_DEF_RE.",
                  file=sys.stderr)
            return 2
        # ★ Mode-appropriate floors, and each must REJECT THE OTHER MODE'S
        # CORPUS rather than report it clean.
        #
        # `--min-binds` cannot do this job: the native corpus has ZERO binds by
        # construction, so the bind floor would reject every valid corpus for
        # this mode and accept none. And a floor on safepoints alone is not
        # enough either — `opt` exits 0 on a module with nothing to rewrite, so
        # a corpus copied through un-rewritten parses fine, contains no
        # safepoints AND no relocates, and would otherwise print a serene
        # "0 hazards". Three separate floors because they fail for three
        # different reasons and the message has to say which.
        if n_sp < ns.min_statepoints:
            print(f"error: {n_sp} gc.statepoint(s) in the corpus, need at least "
                  f"{ns.min_statepoints}. Either this is the SHADOW corpus "
                  "(take the IR of the native lowering), "
                  "or the RS4GC rewrite did not run. A clean verdict "
                  "over zero safepoints is a statement about nothing.",
                  file=sys.stderr)
            return 2
        if n_reloc < ns.min_relocates:
            print(f"error: {n_reloc} gc.relocate call(s), need at least "
                  f"{ns.min_relocates}. Safepoints without relocations means "
                  "the corpus was copied through un-rewritten, or codegen "
                  "stopped producing `ptr addrspace(1)` roots for LLVM to "
                  "track.", file=sys.stderr)
            return 2
        if n_live < ns.min_live_bundles:
            print(f"error: {n_live} safepoint(s) carried a non-empty "
                  f"\"gc-live\" bundle, need at least {ns.min_live_bundles}. "
                  "Safepoints that record no roots are what an UNROOTED build "
                  "looks like; this mode's subject would not have run.",
                  file=sys.stderr)
            return 2
        if funcs_floor_violated():
            return 2
        rc = run_statepoints(
            parsed, poll_reaching, verbose, moving_only, allowlist,
            ns.max_stale, ns.max_unrooted,
            source_opts={"assume_boxes_in_gc_heap": ns.assume_boxes_in_gc_heap})
        # --- can this gate still fail? -----------------------------------
        #
        # UNCONDITIONALLY, not after an early `return rc`. The bind-anchored
        # path puts its seeded proof below the return for real violations, so a
        # run that finds something never demonstrates that it could have found
        # something ELSE -- and the one run whose "can it fail" arm you most
        # want is the one that is already telling you something.
        if ns.seeded_violations:
            rc = seeded_statepoint_test(paths, moving_only,
                                        ns.seeded_violations, verbose) or rc
        return rc

    if ns.stale_registers:
        # `--min-binds` is a CORPUS-sanity assertion, not a bind-anchored-check
        # detail, so it has to be honoured here too. `heap_source_kind` decides
        # a `slotload` is a heap-value source by looking the pointer up in
        # `slot_of_alloca`, and that map is built from the same `BIND_RE`
        # (`stale_uses_in_function`). Compile the corpus with
        # a native target (or with a broken `--trace llvm`) and
        # every shadow-slot source vanishes: `run_stale` reports `total 0`,
        # exits 0, and looks exactly like a corpus with no stale registers in
        # it. That is hazard 4 -- the gate runs but its subject never did.
        if n_binds < ns.min_binds:
            print(f"error: {n_binds} root store(s) in the corpus, need at "
                  f"least {ns.min_binds}. The stale-register scan derives its "
                  "shadow-slot sources from those stores, so a clean verdict "
                  "here means the IR was not the IR you think it is "
                  "(compile with --target wasi --no-link for shadow roots).", file=sys.stderr)
            return 2
        # Breadth, same as the bind-anchored path applies below. A corpus can
        # carry plenty of root stores and still be one module deep.
        if funcs_floor_violated():
            return 2
        return run_stale(parsed, poll_reaching, verbose, moving_only,
                         ns.fatal_sinks, ns.max_stale)

    if ns.unrooted_allocas:
        total = 0
        moving_total = 0
        per_fn = defaultdict(int)
        out = []
        n_allocas = 0
        source_opts = {"assume_boxes_in_gc_heap": ns.assume_boxes_in_gc_heap}
        exempt_counts = defaultdict(int)
        discharged = []
        for mod, fs in parsed:
            for f in fs:
                for b in f.blocks:
                    for ins in f.insns[b]:
                        am = ALLOCA_RE.match(ins.text)
                        if am and any(am.group(2).strip().startswith(t)
                                      for t in GC_CAPABLE_ALLOCA_TYPES):
                            n_allocas += 1
                for v in check_func_unrooted_allocas(mod, f, moving_only,
                                                     poll_reaching,
                                                     source_opts,
                                                     exempt_counts,
                                                     discharged):
                    total += 1
                    per_fn[v.func] += 1
                    if v.moving:
                        moving_total += 1
                    cs = sorted({c.callee for c in v.collectors})
                    out.append(
                        f"{mod}::{v.func}\n"
                        f"  alloca : {v.alloca.text.strip()}\n"
                        f"  store  : {v.store.text.strip()}\n"
                        f"  load   : {v.load.text.strip()}\n"
                        f"  between: {', '.join(cs[:8])}"
                        f"{'  (+%d more)' % (len(cs) - 8) if len(cs) > 8 else ''}\n"
                        f"  MOVING : {('YES via ' + ', '.join(v.movers[:3])) if v.moving else 'no'}\n"
                    )
        if verbose:
            print("\n".join(out))
        print(f"=== files: {len(paths)}   gc-capable allocas: {n_allocas}   "
              f"unrooted-alloca violations: {total}"
              f"   (moving-minor reachable: {moving_total})")
        for k, n in sorted(per_fn.items(), key=lambda kv: -kv[1])[:20]:
            print(f"  {n:6d}  {k}")
        # A zero verdict is only meaningful next to what was EXEMPTED. Without
        # this line, "the corpus is clean" and "the corpus is entirely
        # exempted" print identically -- and the exemptions are the newest and
        # least-weathered part of the check.
        if exempt_counts:
            print("=== suppressed by an IMMOVABLE_SOURCES exemption "
                  "(#7210: rewritten location, immovable object):")
            by_key = {s.key: s for s in IMMOVABLE_SOURCES}
            for k, n in sorted(exempt_counts.items(), key=lambda kv: -kv[1]):
                src = by_key.get(k)
                knob = f"  (--{src.knob.replace('_', '-')} re-reports these)" if src else ""
                print(f"  {n:6d}  {k}{knob}")
        else:
            print("=== suppressed by an IMMOVABLE_SOURCES exemption: none")
        # The same rule for the flag correlation: a discharge is a decision
        # the window did not make, so it is counted and, under -v, named.
        print(f"=== discharged by flag correlation (no flag-consistent path "
              f"store -> collection -> load): {len(discharged)} "
              f"(store, load) pair(s) in "
              f"{len({(m_, fn_) for m_, fn_, _r in discharged})} function(s)")
        if verbose:
            for m_, fn_, r_ in sorted(set(discharged)):
                print(f"  {m_}::{fn_}  %{r_}")
        # Liveness floor: the subject here is the alloca population, not the
        # bind population, so `--min-binds` would certify the wrong thing.
        if n_allocas < ns.min_binds:
            print(f"error: {n_allocas} gc-capable alloca(s) in the corpus, need "
                  f"at least {ns.min_binds}. Nothing was checked.", file=sys.stderr)
            return 2
        if funcs_floor_violated():
            return 2
        return 1 if total else 0

    found = []
    for mod, fs in parsed:
        for f in fs:
            found.extend(check_func(mod, f, moving_only, poll_reaching, anchor))

    suppressed, remaining = apply_allowlist(found, allowlist)

    def render(v):
        cs = sorted({c.callee for c in v.collectors})
        return (
            f"{v.module}::{v.func}\n"
            f"  alloc  : {v.alloc.text.strip()}\n"
            f"  store  : {v.store.text.strip()}\n"
            f"  bind   : slot {v.slot}  {v.bind.text.strip()}\n"
            f"  between: {', '.join(cs[:8])}"
            f"{'  (+%d more)' % (len(cs) - 8) if len(cs) > 8 else ''}\n"
            f"  MOVING : {('YES via ' + ', '.join(v.movers[:3])) if v.moving else 'no'}\n"
            f"  fingerprint: {v.fingerprint}\n"
        )

    total = len(found)
    moving_total = sum(1 for v in found if v.moving)
    per_kind = defaultdict(int)
    per_kind_moving = defaultdict(int)
    for v in found:
        per_kind[v.alloc.callee] += 1
        if v.moving:
            per_kind_moving[v.alloc.callee] += 1

    if verbose:
        print("\n".join(render(v) for v in found))

    # The breadth line CI reads. Printing functions and modules -- not just a
    # violation count -- is what makes a silently-empty or silently-shrunken run
    # visible in the log instead of indistinguishable from a clean one.
    print(f"=== checked {n_funcs} functions / {len(parsed)} modules "
          f"({len(paths)} .ll files, {n_binds} root stores)")
    print(f"=== violations: {total}   (moving-minor reachable: {moving_total})")
    if allowlist:
        print(f"=== allowlisted: {len(suppressed)} hit(s) across "
              f"{len(allowlist)} entr(y/ies);  unallowed: {len(remaining)}")
    for k, n in sorted(per_kind.items(), key=lambda kv: -kv[1]):
        print(f"  {n:6d}  ({per_kind_moving.get(k, 0):5d} moving)  {k}")

    # --- subject-liveness assertions, before any verdict is announced -------
    if n_binds < ns.min_binds:
        print(f"error: {n_binds} root store(s) in the corpus, need at least "
              f"{ns.min_binds}. The subject of this check never ran — a clean "
              "verdict here means the IR was not the IR you think it is "
              "(compile with --target wasi --no-link for shadow roots).", file=sys.stderr)
        return 2
    if funcs_floor_violated():
        return 2

    # --- allowlist hygiene --------------------------------------------------
    #
    # Both reports are printed before either return. Fixing one violation and
    # introducing a different one in the same PR makes an entry stale AND
    # produces an uncovered violation; returning on the stale entry first would
    # print only the bookkeeping problem and hide the actual new bug -- the one
    # finding this gate exists for.
    stale = stale_entries(allowlist)
    if stale:
        print("error: allowlist entries matched nothing:", file=sys.stderr)
        for e in stale:
            print(f"  {e.fingerprint}  ({e.issue})", file=sys.stderr)
        print("Either the violation was fixed — delete the entry in the same "
              "PR, that is the ratchet — or the corpus shrank and no longer "
              "contains the module it names, which means this run checked less "
              "than it claims to.", file=sys.stderr)

    if remaining:
        if not verbose:
            print("\n".join(render(v) for v in remaining))
        print(f"error: {len(remaining)} GC root-dominance violation(s) not "
              "covered by the allowlist.", file=sys.stderr)
        print("A GC-managed value is live across a collection point without "
              "being reachable from a root. See docs/src/internals/"
              "gc-rooting-invariant.md. If this is genuinely known and tracked, "
              "add an entry with an issue and a justification — never a count "
              "bump.", file=sys.stderr)

    # A stale entry is the more specific diagnosis (the allowlist itself is
    # wrong), so it keeps its exit code where both fire.
    if stale:
        return 2
    if remaining:
        return 1

    # --- can this gate still fail? ------------------------------------------
    if ns.seeded_violations:
        rc = seeded_violation_test(paths, moving_only, anchor,
                                   ns.seeded_violations, verbose)
        if rc:
            return rc

    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except MalformedIR as exc:
        print(f"error: {exc}", file=sys.stderr)
        sys.exit(2)
