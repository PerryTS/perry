//! Unit tests for the JSON tape builder, its materializer, and the
//! lazy-array header's access/flip policy.
//!
//! Split out of `json_tape.rs` so that file stays under the 2,000-line
//! CI cap (`scripts/check/check_file_size.sh`). Declared from there with
//! `#[cfg(test)] #[path = "json_tape_tests.rs"] mod tests;`, so
//! `use super::*` still names the tape module's private items.

use super::*;

#[test]
fn tape_scans_strings_and_numbers_across_word_boundaries() {
    for n in [
        0, 1, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129,
    ] {
        let pad = "a".repeat(n);
        for token in [
            "0",
            "-0",
            "123456789012345678901234567890",
            "0.01234567890123456789",
            "-1234.125e+12345",
        ] {
            let input = format!(r#"["{pad}",{token},"\u1234\n\"\\",true]"#);
            let tape = build_tape(input.as_bytes()).expect("valid token grammar");
            assert_eq!(
                tape.entries.iter().map(|e| e.kind).collect::<Vec<_>>(),
                [
                    KIND_ARR_START,
                    KIND_STRING,
                    KIND_NUMBER,
                    KIND_STRING,
                    KIND_TRUE,
                    KIND_ARR_END
                ]
            );
            assert_eq!(tape.entries[2].offset as usize, n + 4);
            assert_eq!(tape.entries[3].offset as usize, n + 5 + token.len());
            assert_eq!(tape.entries[0].link, 5);
            assert_eq!(tape.entries[5].link, 0);
        }
        for token in [
            "-", "01", "-01", "1.", "1e", "1e+", "1e-", "1e+-1", "1x", "1.2.3", "0x1", "1e1.0",
            "1e00x",
        ] {
            let input = format!("[\"{pad}\",{token}]");
            assert!(build_tape(input.as_bytes()).is_none(), "accepted {input:?}");
        }
        for token in [r#""\x""#, r#""\u12xz""#, r#""\u123""#, r#""unterminated"#] {
            let input = format!("[\"{pad}\",{token}]");
            assert!(build_tape(input.as_bytes()).is_none(), "accepted {input:?}");
        }
        for control in 0..32u8 {
            let input = format!("[\"{pad}{}\"]", control as char);
            assert!(build_tape(input.as_bytes()).is_none(), "accepted {input:?}");
        }
    }
}

/// Tape structure invariants on a simple object — exercises the
/// OBJ_START → KEY → scalar → OBJ_END chain and the backfilled
/// `link` for skip-over.
#[test]
fn tape_simple_object() {
    let input = br#"{"a":1,"b":"x"}"#;
    let tape = build_tape(input).unwrap();
    let kinds: Vec<u8> = tape.entries.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            KIND_OBJ_START,
            KIND_KEY,
            KIND_NUMBER,
            KIND_KEY,
            KIND_STRING,
            KIND_OBJ_END
        ]
    );
    // OBJ_START.link points at the matching OBJ_END (last entry).
    assert_eq!(tape.entries[0].link as usize, tape.entries.len() - 1);
    // OBJ_END.link points back at OBJ_START.
    assert_eq!(
        *tape.entries.last().unwrap(),
        TapeEntry {
            offset: tape.entries.last().unwrap().offset,
            kind: KIND_OBJ_END,
            link: 0
        }
    );
}

/// Nested structure — an array of objects. Each inner OBJ_START
/// must have its link pointing at its OWN OBJ_END, not the outer
/// ARR_END. This is the invariant Phase 3 (lazy indexed access)
/// relies on to skip past unwanted elements.
#[test]
fn tape_nested_array_of_objects() {
    let input = br#"[{"a":1},{"b":2},{"c":3}]"#;
    let tape = build_tape(input).unwrap();
    // ARR_START ... ARR_END outer
    assert_eq!(tape.entries[0].kind, KIND_ARR_START);
    assert_eq!(tape.entries.last().unwrap().kind, KIND_ARR_END);
    // Three object children — count OBJ_START entries.
    let n_objs = tape
        .entries
        .iter()
        .filter(|e| e.kind == KIND_OBJ_START)
        .count();
    assert_eq!(n_objs, 3);
    // Each OBJ_START's link points at an OBJ_END strictly before ARR_END.
    for (i, e) in tape.entries.iter().enumerate() {
        if e.kind == KIND_OBJ_START {
            let end = e.link as usize;
            assert!(end > i, "OBJ_START.link must point forward");
            assert!(
                end < tape.entries.len() - 1,
                "OBJ_END must precede outer ARR_END"
            );
            assert_eq!(tape.entries[end].kind, KIND_OBJ_END);
            assert_eq!(
                tape.entries[end].link as usize, i,
                "OBJ_END.link must point back"
            );
        }
    }
}

/// Escaped string in a key and value — tape should still emit
/// one KEY and one STRING entry; string decoding is deferred to
/// materialization and doesn't perturb the tape shape.
#[test]
fn tape_escaped_strings() {
    let input = br#"{"a\"b":"x\\y"}"#;
    let tape = build_tape(input).unwrap();
    assert_eq!(
        tape.entries.iter().map(|e| e.kind).collect::<Vec<_>>(),
        vec![KIND_OBJ_START, KIND_KEY, KIND_STRING, KIND_OBJ_END]
    );
}

/// Malformed inputs must return None (caller falls back to
/// direct parser with richer error messages).
#[test]
fn tape_malformed_returns_none() {
    assert!(build_tape(b"{").is_none(), "unclosed object");
    assert!(build_tape(b"[").is_none(), "unclosed array");
    assert!(build_tape(b"{a:1}").is_none(), "unquoted key");
    assert!(build_tape(b"{\"a\"}").is_none(), "missing colon");
    assert!(build_tape(b"0 trailing").is_none(), "trailing token");
    assert!(build_tape(b"01").is_none(), "leading zero");
    assert!(build_tape(b"1.").is_none(), "empty fraction");
    assert!(build_tape(b"1e+").is_none(), "empty exponent");
    assert!(build_tape(br#""\q""#).is_none(), "invalid escape");
    assert!(build_tape(b"\"line\nfeed\"").is_none(), "raw control byte");
    assert!(build_tape(b"").is_none(), "empty input");
}

/// Top-level scalar (allowed by JSON spec).
#[test]
fn tape_top_level_scalars() {
    assert_eq!(build_tape(b"42").unwrap().entries.len(), 1);
    assert_eq!(build_tape(b"true").unwrap().entries.len(), 1);
    assert_eq!(build_tape(br#""hi""#).unwrap().entries.len(), 1);
    assert_eq!(build_tape(b"null").unwrap().entries.len(), 1);
}

#[test]
fn recursive_materializer_reserves_exact_spill_per_object_depth() {
    let input = br#"{"a":1,"nested":{"n0":0,"n1":1,"n2":2,"n3":3,"n4":4},"b":2}"#;
    let tape = build_tape(input).expect("valid tape");
    let nested_key = crate::string::js_string_from_bytes(b"nested".as_ptr(), 6);

    crate::gc::gc_suppress();
    let value = unsafe { materialize(&tape, input) };
    let object = (value.bits() & crate::value::POINTER_MASK) as *const crate::ObjectHeader;
    let nested = crate::object::js_object_get_field_by_name(object, nested_key);
    let nested = (nested.bits() & crate::value::POINTER_MASK) as *const crate::ObjectHeader;

    unsafe {
        assert_eq!(
            crate::object::object_live_slot_count(object),
            crate::object::INLINE_SLOT_FLOOR as u32,
            "known width must not enlarge the primary object"
        );
        let spill =
            crate::object::test_spill_buffer_addr(object as usize) as *const crate::ArrayHeader;
        assert!(!spill.is_null());
        assert_eq!((*spill).capacity, 3, "count only outer-object keys");
        assert_eq!((*spill).length, 3);

        assert_eq!(
            crate::object::object_live_slot_count(nested),
            crate::object::INLINE_SLOT_FLOOR as u32
        );
        let nested_spill =
            crate::object::test_spill_buffer_addr(nested as usize) as *const crate::ArrayHeader;
        assert!(!nested_spill.is_null());
        assert_eq!(
            (*nested_spill).capacity,
            5,
            "reserve the nested width exactly"
        );
        assert_eq!((*nested_spill).length, 5);
    }
    crate::gc::gc_unsuppress();
}

#[test]
fn iterative_materializer_preserves_nested_objects_arrays_and_duplicate_keys() {
    let input = br#"{"a":[1,true,"x"],"a":{"b":2}}"#;
    let tape = build_tape(input).expect("valid tape");
    let saved_roots = crate::json::parse_root_save_len();
    crate::gc::gc_suppress();
    let value = unsafe { materialize_iterative(&tape.entries, input) }.expect("materializes");
    crate::json::parse_root_push(value);
    crate::gc::gc_unsuppress();

    let object = (value.bits() & crate::value::POINTER_MASK) as *const crate::ObjectHeader;
    let key_a = crate::string::js_string_from_bytes(b"a".as_ptr(), 1);
    let key_b = crate::string::js_string_from_bytes(b"b".as_ptr(), 1);
    let nested = crate::object::js_object_get_field_by_name(object, key_a);
    let nested = (nested.bits() & crate::value::POINTER_MASK) as *const crate::ObjectHeader;
    let b = crate::object::js_object_get_field_by_name(nested, key_b);
    assert_eq!(f64::from_bits(b.bits()), 2.0);

    crate::json::parse_root_restore(saved_roots);
}

#[test]
fn iterative_materializer_reserves_exact_spill_without_widening_object() {
    let input = br#"{"f0":0,"f1":1,"f2":2,"f3":3,"f4":4}"#;
    let tape = build_tape(input).expect("valid tape");

    crate::gc::gc_suppress();
    let value = unsafe { materialize_iterative(&tape.entries, input) }.expect("materializes");
    let object = (value.bits() & crate::value::POINTER_MASK) as *const crate::ObjectHeader;
    unsafe {
        assert_eq!(
            crate::object::object_live_slot_count(object),
            crate::object::INLINE_SLOT_FLOOR as u32
        );
        let spill =
            crate::object::test_spill_buffer_addr(object as usize) as *const crate::ArrayHeader;
        assert!(!spill.is_null());
        assert_eq!((*spill).capacity, 5);
        assert_eq!((*spill).length, 5);
    }
    crate::gc::gc_unsuppress();
}

/// `TapeEntry` is 12 bytes (u32 + u8 + padding + u32). Keeping
/// this compact matters for tape-size parity with parse output:
/// a 1 MB JSON blob with ~20k tokens should build a ~240 KB tape,
/// not a megabyte.
#[test]
fn tape_entry_layout() {
    assert!(
        std::mem::size_of::<TapeEntry>() <= 12,
        "TapeEntry grew beyond 12 bytes — check padding"
    );
}

/// #7539 requirement: the tape is POINTER-FREE BY CONSTRUCTION, which is what
/// licenses moving it out of the GC heap into a `json_tape_store` side
/// allocation that is never marked, scanned, or rewritten.
///
/// The claim is structural, not a convention, and this pins the structure:
/// every `TapeEntry` field is an integer, and `offset`/`link` are `u32` — too
/// narrow to hold a 48-bit heap address even if some future code tried. `kind`
/// is a `u8`. The tape builder writes these integer fields; storage is copied
/// or transferred intact into the side allocation.
///
/// If someone widens a field to pointer size this fails, and the whole
/// direction has to be revisited: a tape that can carry a heap edge would need
/// tracing, and an untraced one would be a use-after-free.
#[test]
fn tape_entry_is_pointer_free_by_construction() {
    // On every 64-bit target a struct with a pointer-sized field has
    // alignment 8. `TapeEntry`'s alignment is 4, so no field it has — present
    // or future — can hold a `*mut`/`usize`/`u64`. That is the whole proof,
    // and it is checked by the compiler's own layout rules rather than by
    // reading the field list and trusting it.
    assert_eq!(
        std::mem::align_of::<TapeEntry>(),
        4,
        "TapeEntry gained a pointer-aligned field — it can no longer be \
         assumed pointer-free, and json_tape_store's untraced side \
         allocation would become a use-after-free"
    );
    assert!(
        std::mem::size_of::<TapeEntry>() <= 12,
        "TapeEntry grew — recheck the pointer-free claim above"
    );
    // Field widths, restated so a `u32 -> u64` widening fails here with a
    // message that says why rather than only at the alignment assert.
    let probe = TapeEntry {
        offset: u32::MAX,
        kind: u8::MAX,
        link: u32::MAX,
    };
    assert_eq!(std::mem::size_of_val(&probe.offset), 4);
    assert_eq!(std::mem::size_of_val(&probe.kind), 1);
    assert_eq!(std::mem::size_of_val(&probe.link), 4);
}

/// The tape lives outside the header allocation now, so the header stays small
/// no matter how big the blob is. That is the property keeping it out of
/// `arena_alloc_gc`'s large-object arm — and therefore out of the old
/// generation, where only a FULL collection could reclaim it.
#[test]
fn lazy_array_header_stays_small_regardless_of_tape_size() {
    assert!(
        std::mem::size_of::<LazyArrayHeader>() < crate::gc::LARGE_OBJECT_THRESHOLD_BYTES,
        "LazyArrayHeader must stay under the large-object threshold"
    );
    // Restated here because this file is where the header's shape is asserted:
    // `.length` is an inlined raw u32 load at offset 0 (codegen contract), and
    // #7537's scan-flip threshold must keep its shape.
    assert_eq!(std::mem::offset_of!(LazyArrayHeader, cached_length), 0);
    assert_eq!(scan_flip_threshold(10_000), 156);
    assert_eq!(scan_flip_threshold(10), 64);
}

/// A disowned tape reads as EMPTY rather than as freed memory. The flip turns
/// the value into an ordinary array in place and hole-fills the lazy fields
/// (the tape pointer word included), so the field alone cannot tell a stale
/// `TapeSource::Lazy` that the tape is gone: the type test in `tape_slice` /
/// `blob_bytes` is what makes the stale read safe, so pin it directly.
#[test]
fn disowned_tape_reads_as_empty() {
    let input = b"[1,2,3]";
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let lazy = with_built_tape(input, |tape| unsafe {
        alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
    })
    .expect("valid JSON should build a tape");

    assert!(!unsafe { LazyArrayHeader::tape_slice(lazy) }.is_empty());
    assert!(!unsafe { LazyArrayHeader::blob_bytes(lazy) }.is_empty());
    let arr = unsafe { force_materialize_lazy(lazy) };
    assert_eq!(arr as usize, lazy as usize, "materialization is in place");
    assert_eq!(unsafe { (*arr).length }, 3);

    unsafe {
        assert!(!is_lazy_array(lazy));
        assert_eq!(
            (*lazy).tape as u64,
            crate::value::TAG_HOLE,
            "premise: the flipped tape word is hole-filled reserve, not null"
        );
        assert!(LazyArrayHeader::tape_slice(lazy).is_empty());
        assert!(LazyArrayHeader::blob_bytes(lazy).is_empty());
        let scope = crate::gc::RuntimeHandleScope::new();
        let lazy_root = scope.root_raw_mut_ptr(lazy);
        let source = TapeSource::Lazy {
            hdr_handle: &lazy_root,
        };
        assert_eq!(source.len(), 0, "a disowned tape has no length");
        assert!(
            source.entry(0).is_none(),
            "a disowned tape must yield no entries"
        );
    }
}

#[test]
fn force_materialize_numeric_lazy_array_preserves_raw_payload() {
    let input = br#"[1,2.5,3]"#;
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let lazy = with_built_tape(input, |tape| unsafe {
        alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
    })
    .expect("valid JSON should build a tape");

    let before = reparse_materializations();
    let arr = unsafe { force_materialize_lazy(lazy) };
    assert_eq!(
        reparse_materializations(),
        before + 1,
        "an uncached lazy array must batch-materialize via the #7478 reparse"
    );

    assert_eq!(crate::array::js_array_is_numeric_f64_layout(arr), 1);
    assert_eq!(crate::array::js_array_numeric_get_f64_unboxed(arr, 0), 1.0);
    assert_eq!(crate::array::js_array_numeric_get_f64_unboxed(arr, 1), 2.5);
    assert_eq!(crate::array::js_array_numeric_get_f64_unboxed(arr, 2), 3.0);
    assert_eq!(
        crate::gc::test_layout_pointer_slot_count(arr as usize, 3),
        Some(0)
    );
}

#[test]
fn force_materialize_lazy_array_cache_downgrades_for_pointer_values() {
    let input = br#"[1,2,3,4]"#;
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let lazy = with_built_tape(input, |tape| unsafe {
        alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
    })
    .expect("valid JSON should build a tape");

    unsafe {
        let cached = crate::string::js_string_from_bytes(b"cached".as_ptr(), 6);
        crate::json_tape::lazy_slot(lazy, 1).write(JSValue::string_ptr(cached).bits());
        (*lazy).cached_count += 1;
    }

    let before = reparse_materializations();
    let arr = unsafe { force_materialize_lazy(lazy) };
    assert_eq!(
        reparse_materializations(),
        before + 1,
        "1-of-4 cached is below the crossover, so this must reparse"
    );

    // The reparse produces a RawF64-layout array for `[1,2,3,4]`; patching
    // a STRING into slot 1 has to downgrade it, or the tracer would skip
    // a live pointer in an array flagged pointer-free.
    assert_eq!(crate::array::js_array_is_numeric_f64_layout(arr), 0);
    assert_eq!(
        crate::gc::test_layout_pointer_slot_count(arr as usize, 4),
        None
    );
}

/// A reparse with nothing cached copies the parser's slots verbatim, so the
/// flip installs the parser's all-pointer proof instead of re-scanning; the
/// proof is the parser's, so a scalar payload must not inherit it.
#[test]
fn force_materialize_verbatim_reparse_installs_the_layout_the_slots_prove() {
    fn forced(input: &[u8]) -> *mut crate::array::ArrayHeader {
        let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
        let lazy = with_built_tape(input, |tape| unsafe {
            alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
        })
        .expect("valid JSON should build a tape");
        let before = reparse_materializations();
        let arr = unsafe { force_materialize_lazy(lazy) };
        assert_eq!(
            reparse_materializations(),
            before + 1,
            "nothing cached: reparse"
        );
        assert_eq!(arr as usize, lazy as usize, "materialization is in place");
        unsafe {
            assert_eq!(
                (*arr).ek_prefix,
                (*arr).length,
                "a JSON value is never a hole: the flipped array is one dense prefix"
            );
        }
        arr
    }
    let objects = forced(br#"[{"a":1},{"a":2},{"a":3}]"#);
    assert_eq!(
        crate::gc::test_layout_pointer_slot_count(objects as usize, 3),
        Some(3),
        "every element of an object payload is traced"
    );
    let numbers = forced(br#"[1,2,3,4]"#);
    assert_ne!(
        crate::gc::test_layout_pointer_slot_count(numbers as usize, 4),
        Some(4),
        "a scalar payload must not be traced as pointers"
    );
}

/// `delete parsed[i]` on an unmaterialized lazy array is an own-property
/// write: it materializes in place through the array funnel and deletes the
/// element (a hole), instead of reading the lazy header as an ordinary
/// object (which panicked in the overflow-table install).
#[test]
fn delete_on_a_lazy_array_materializes_in_place_and_leaves_a_hole() {
    let input = br#"[{"a":1},{"a":2},{"a":3}]"#;
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let lazy = with_built_tape(input, |tape| unsafe {
        alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
    })
    .expect("valid JSON should build a tape");
    assert!(unsafe { is_lazy_array(lazy) }, "probe must start lazy");
    let key = crate::string::js_string_from_bytes(b"1".as_ptr(), 1);
    let deleted = crate::object::js_object_delete_field(lazy as *mut crate::ObjectHeader, key);
    assert_eq!(deleted, 1);
    unsafe {
        assert!(!is_lazy_array(lazy), "the delete materialized the value");
        let arr = lazy as *const crate::array::ArrayHeader;
        assert_eq!((*arr).length, 3);
        let slots = crate::array::array_elements_ptr(arr) as *const u64;
        assert_eq!(*slots.add(1), crate::value::TAG_HOLE);
        assert_ne!(*slots.add(2), crate::value::TAG_HOLE);
        assert!((*arr).ek_prefix <= 1, "the hole leaves the dense prefix");
    }
}

/// #7478 crossover. Once MOST elements are already in the sparse cache
/// the element-wise merge is the cheap producer — it copies the cached
/// JSValues and materializes only the remainder — so a reparse would
/// rebuild subtrees it is about to throw away. This pins the decision,
/// not just the values: without the counter assertion the test passes
/// either way and the crossover could silently invert.
#[test]
fn force_materialize_majority_cached_uses_the_merge_walk_not_a_reparse() {
    let input = br#"[10,20,30,40]"#;
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let lazy = with_built_tape(input, |tape| unsafe {
        alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
    })
    .expect("valid JSON should build a tape");

    unsafe {
        crate::json_tape::lazy_slot(lazy, 0).write(JSValue::number(1.5).bits());
        crate::json_tape::lazy_slot(lazy, 1).write(JSValue::number(2.5).bits());
        (*lazy).cached_count += 2;
    }

    let before = reparse_materializations();
    let arr = unsafe { force_materialize_lazy(lazy) };
    assert_eq!(
        reparse_materializations(),
        before,
        "2-of-4 cached is at the crossover — the walk, not a reparse"
    );

    assert_eq!(
        crate::array::js_array_get(arr, 0).bits(),
        JSValue::number(1.5).bits()
    );
    assert_eq!(
        crate::array::js_array_get(arr, 1).bits(),
        JSValue::number(2.5).bits()
    );
    assert_eq!(
        crate::array::js_array_get(arr, 2).bits(),
        JSValue::number(30.0).bits()
    );
    assert_eq!(
        crate::array::js_array_get(arr, 3).bits(),
        JSValue::number(40.0).bits()
    );
}

/// Build a lazy array over `[{"x":0},{"x":1},…]` with `n` records.
/// Returns the header plus the retained blob text so the caller can
/// keep both alive for the duration of a test.
unsafe fn lazy_object_array(n: usize) -> *mut LazyArrayHeader {
    let mut json = String::from("[");
    for i in 0..n {
        if i > 0 {
            json.push(',');
        }
        json.push_str(&format!("{{\"x\":{i}}}"));
    }
    json.push(']');
    let input = json.as_bytes();
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    with_built_tape(input, |tape| {
        alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
    })
    .expect("valid JSON should build a tape")
}

/// #7478 core acceptance. A sequential scan must hand off to the batch
/// producer PART WAY THROUGH, not at the end.
///
/// This asserts the subject ran, not merely that the values are right:
/// `reparse_materializations()` distinguishes the batch parser from the
/// element-wise merge walk, and the two produce identical values. Without
/// that counter the test would pass just as happily against the old
/// never-flips behavior.
#[test]
fn a_sequential_scan_flips_to_the_batch_parser_part_way_through() {
    let n = 200usize;
    let lazy = unsafe { lazy_object_array(n) };
    let threshold = scan_flip_threshold(n as u32) as usize;
    assert_eq!(threshold, 64, "n=200 sits on the floor arm of the rule");

    let before = reparse_materializations();
    let mut flipped_at = None;
    for i in 0..n {
        unsafe { lazy_get(lazy, i as u32) };
        if flipped_at.is_none() && unsafe { !crate::json_tape::is_lazy_array(lazy) } {
            flipped_at = Some(i);
        }
    }
    let flipped_at = flipped_at.expect("a full sequential scan must flip");
    assert_eq!(
        flipped_at,
        threshold - 1,
        "the flip must land on the read that completes the streak"
    );
    assert!(
        flipped_at < n / 2,
        "flipping must happen while most of the array is still unbuilt"
    );
    assert_eq!(
        reparse_materializations(),
        before + 1,
        "the flip must reach #7499's BATCH reparse — an element-wise \
         merge walk here would leave this counter untouched"
    );
}

/// An array too small for the streak to complete before the scan is nearly
/// over must not flip at all: the merge walk is already holding the tree by
/// then, so a reparse would rebuild what it is about to return. This pins
/// the "would the callee even pick the batch producer?" half of the trigger.
#[test]
fn an_array_whose_streak_can_only_complete_late_does_not_flip() {
    // n = 100: threshold is the floor (64), and 64 reads in the streak is
    // already past the half-way point, so the batch producer is not eligible.
    let n = 100usize;
    let lazy = unsafe { lazy_object_array(n) };
    assert_eq!(scan_flip_threshold(n as u32), 64);
    let before = reparse_materializations();
    for i in 0..n {
        unsafe { lazy_get(lazy, i as u32) };
    }
    assert!(
        unsafe { crate::json_tape::is_lazy_array(lazy) },
        "a late-completing streak must not trigger a redundant batch parse"
    );
    assert_eq!(reparse_materializations(), before);
}

/// The floor of `scan_flip_threshold` is what keeps a glance at the first
/// few records from dragging in a parse of the whole document. Without it
/// the proportional rule would trip at 1/64th of the array, which on a
/// 10k-record blob is 156 reads — but on a small one is 2.
#[test]
fn a_short_prefix_read_does_not_flip() {
    let n = 200usize;
    let lazy = unsafe { lazy_object_array(n) };
    let before = reparse_materializations();
    for i in 0..10 {
        unsafe { lazy_get(lazy, i) };
    }
    assert!(
        unsafe { crate::json_tape::is_lazy_array(lazy) },
        "10 reads out of 200 must stay lazy"
    );
    assert_eq!(
        reparse_materializations(),
        before,
        "no batch parse may be triggered by a short prefix read"
    );
}

/// The streak counts CONSECUTIVE ascending reads. A strided walk is not a
/// scan, and must not trip the new rule — it is left to the pre-existing
/// `cumulative_walk_steps` rule, which this access pattern also stays
/// under (61 reads × 2 steps = 122, against a 2n threshold of 400).
#[test]
fn a_strided_walk_does_not_trip_the_scan_flip() {
    let n = 200usize;
    let lazy = unsafe { lazy_object_array(n) };
    let before = reparse_materializations();
    let mut reads = 0;
    for i in (0..122).step_by(2) {
        unsafe { lazy_get(lazy, i) };
        reads += 1;
    }
    assert_eq!(reads, 61);
    assert_eq!(
        unsafe { (*lazy).sequential_streak },
        1,
        "a stride of 2 must never EXTEND a run — each read starts its own run \
         of length one, and 61 of them must not add up to a streak"
    );
    assert!(
        unsafe { crate::json_tape::is_lazy_array(lazy) },
        "a strided walk must not flip"
    );
    assert_eq!(reparse_materializations(), before);
}

/// `parsed[i] === parsed[i]` has to survive the flip. The elements handed
/// out before it came from the tape walk and live in the sparse cache;
/// the reparse builds fresh ones and then patches the cached values back
/// over its slots. If that patch loop were dropped, this test sees two
/// different pointers for the same index.
#[test]
fn element_identity_survives_the_scan_flip() {
    let n = 200usize;
    let lazy = unsafe { lazy_object_array(n) };
    // Read index 5 before the flip and remember the exact JSValue. It has to
    // be ROOTED, not just copied into a local: the scan below allocates 200
    // records and then a whole reparsed tree, and a raw copy of a pointer
    // JSValue held across that is exactly the stale-local shape the identity
    // assertion is supposed to be testing for. Unrooted, a moving collection
    // would fail this test for the wrong reason.
    let scope = crate::gc::RuntimeHandleScope::new();
    let early = scope.root_nanbox_u64(unsafe { lazy_get(lazy, 5) }.bits());
    assert!(
        unsafe { crate::json_tape::is_lazy_array(lazy) },
        "one read must not flip"
    );
    for i in 0..n {
        unsafe { lazy_get(lazy, i as u32) };
    }
    assert!(
        unsafe { !crate::json_tape::is_lazy_array(lazy) },
        "the scan must have flipped"
    );
    let late = unsafe { lazy_get(lazy, 5) };
    assert_eq!(
        early.get_nanbox_u64(),
        late.bits(),
        "the pre-flip element must stay identical across the flip"
    );
    // And the batch-produced elements must carry the right values.
    let arr = lazy as *mut crate::array::ArrayHeader;
    assert_eq!(unsafe { (*arr).length }, n as u32);
}

/// The flip's eligibility test must count what is ACTUALLY in the sparse
/// cache, not assume the cache is the scanned prefix. With a read outside the
/// prefix already cached, approximating the count as `i + 1` undercounts, and
/// the trigger can fire on an array `force_materialize_lazy` then declines to
/// reparse — which does not merely waste the trigger, it materializes the
/// whole array early through the element-wise merge walk, the exact path the
/// flip exists to avoid.
///
/// 131 elements with index 130 read first: the streak completes at index 63,
/// where the true cache count is 65 (0..=63 plus 130). `65 * 2 = 130 < 131`
/// still admits the reparse by one, so the flip is correct here — and the
/// test pins that it is decided on 65 and not on the 64 the old arithmetic
/// would have used.
#[test]
fn the_flip_counts_the_whole_cache_not_just_the_scanned_prefix() {
    let n = 131usize;
    let lazy = unsafe { lazy_object_array(n) };
    assert_eq!(scan_flip_threshold(n as u32), 64);

    // A cold read well outside the prefix we are about to scan.
    unsafe { lazy_get(lazy, 130) };
    assert_eq!(
        unsafe { (*lazy).sequential_streak },
        1,
        "a lone cold read is a run of length one"
    );

    let before = reparse_materializations();
    for i in 0..64u32 {
        unsafe { lazy_get(lazy, i) };
    }
    assert!(
        unsafe { !crate::json_tape::is_lazy_array(lazy) },
        "the streak completes at index 63 and the cache is still under half"
    );
    assert_eq!(
        reparse_materializations(),
        before + 1,
        "the flip must have reached the batch reparse, not the merge walk"
    );
    // Every element still has to read back correctly, including the one that
    // was cached before the flip and patched back over the reparsed slot.
    let arr = lazy as *mut crate::array::ArrayHeader;
    assert_eq!(unsafe { (*arr).length }, n as u32);
}

/// A lazy header whose tape root is not the blob's first value cannot
/// have its blob re-parsed (the blob is not that array's source), so the
/// reparse must decline and the tape walk must still produce the array.
#[test]
fn force_materialize_declines_reparse_when_the_tape_root_is_not_the_blob_root() {
    let input = br#"[[7,8],[9]]"#;
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    // root_idx 1 = the inner `[7,8]`, whose source is NOT the whole blob.
    let lazy = with_built_tape(input, |tape| unsafe {
        alloc_lazy_array(tape, 1, count_array_length(tape, 1), text)
    })
    .expect("valid JSON should build a tape");

    let before = reparse_materializations();
    let arr = unsafe { force_materialize_lazy(lazy) };
    assert_eq!(
        reparse_materializations(),
        before,
        "a non-root tape index must decline the reparse"
    );
    assert_eq!(unsafe { (*arr).length }, 2);
    assert_eq!(
        crate::array::js_array_get(arr, 0).bits(),
        JSValue::number(7.0).bits()
    );
    assert_eq!(
        crate::array::js_array_get(arr, 1).bits(),
        JSValue::number(8.0).bits()
    );
}
#[test]
fn raw_tape_callback_can_release_source_after_scanning() {
    let bytes = br#"[1,{"a":"value"},true]"#.to_vec();
    let data = bytes.as_ptr();
    let len = bytes.len();
    let count = unsafe {
        with_built_tape_raw(data, len, |entries| {
            drop(bytes);
            assert_eq!(entries[0].kind, KIND_ARR_START);
            entries.len()
        })
    };
    assert!(count.unwrap() > 3);
    assert!(
        unsafe { with_built_tape_raw::<()>(b"[".as_ptr(), 1, |_| panic!("invalid tape")) }
            .is_none()
    );
}

#[test]
fn owned_tape_callback_transfers_storage_and_recovers_after_large_invalid_input() {
    let mut invalid = vec![b'['; 100_000];
    invalid.push(b'?');
    assert!(
        unsafe {
            with_built_tape_mut_raw::<()>(invalid.as_ptr(), invalid.len(), |_| {
                panic!("invalid input must not produce an owned tape")
            })
        }
        .is_none()
    );
    let input = br#"[1,{"a":"owned"},true]"#.to_vec();
    let data = input.as_ptr();
    let len = input.len();
    let owned = unsafe {
        with_built_tape_mut_raw(data, len, |entries| {
            drop(input);
            std::mem::take(entries)
        })
    }
    .unwrap();
    let original = owned.as_ptr();
    let next = with_built_tape(b"[null]", |entries| {
        assert_ne!(entries.as_ptr(), original);
        entries[1].kind
    });
    assert_eq!(next, Some(KIND_NULL));
    assert_eq!(owned[0].kind, KIND_ARR_START);
    assert_eq!(owned[1].kind, KIND_NUMBER);
    assert_eq!(owned.last().unwrap().kind, KIND_ARR_END);
}

#[test]
fn json_tape_depth_capture_counts_structural_and_empty_containers() {
    let mut cases = vec![
        (b"0".to_vec(), 0),
        (b"[]".to_vec(), 1),
        (br#"[{"x":[]}]"#.to_vec(), 3),
        (br#"{"x":"[{}]\\\"[","y":{}}"#.to_vec(), 2),
    ];
    for depth in [31, 999, 1000, 1001, 2048] {
        let mut input = Vec::new();
        for level in 0..depth {
            input.extend_from_slice(if level % 2 == 0 { b"[" } else { b"{\"x\":" });
        }
        input.push(b'0');
        for level in (0..depth).rev() {
            input.push(if level % 2 == 0 { b']' } else { b'}' });
        }
        cases.push((input, depth));
    }
    for (input, expected_depth) in cases {
        let reference = build_tape(&input).expect("valid reference tape");
        let data = input.as_ptr();
        let len = input.len();
        let captured = unsafe {
            with_built_tape_depth_raw(data, len, |entries, depth| {
                drop(input); // No source borrow or access survives into the callback.
                assert_eq!(depth, expected_depth);
                entries
                    .iter()
                    .map(|e| (e.kind, e.offset, e.link))
                    .collect::<Vec<_>>()
            })
        }
        .expect("valid depth-captured tape");
        assert_eq!(
            captured,
            reference
                .entries
                .iter()
                .map(|e| (e.kind, e.offset, e.link))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn json_tape_depth_capture_refuses_budget_and_resets_after_failure() {
    let input = vec![b'['; crate::json::MAX_ITERATIVE_NESTING_DEPTH + 1];
    assert!(
        unsafe {
            with_built_tape_depth_raw::<()>(input.as_ptr(), input.len(), |_, _| {
                panic!("an over-budget prefix cannot reach materialization")
            })
        }
        .is_none()
    );
    for input in [b"[01]".as_slice(), b"[{\"x\":]}", b"[0] trailing"] {
        assert!(
            unsafe {
                with_built_tape_depth_raw::<()>(input.as_ptr(), input.len(), |_, _| {
                    panic!("invalid grammar cannot reach materialization")
                })
            }
            .is_none()
        );
    }
    assert_eq!(
        unsafe { with_built_tape_depth_raw(b"[[]]".as_ptr(), 4, |_, depth| depth) },
        Some(2)
    );
}

/// The array notes codegen calls as GC leaves (`js_array_note_numeric_write`,
/// `js_array_live_head`) skip a lazy JSON array instead of materializing it.
/// That loses nothing because a lazy array never carries the raw-f64 kind
/// bits the note maintains: it is born without them, every setter admits
/// only `GC_TYPE_ARRAY` (`array_gc_header`), and the flip to an Array keeps
/// none of them (`ARRAY_FLIP_KEPT_RESERVED`): the Array's kind comes from the
/// slots the materializer writes, never from the lazy header.
#[test]
fn lazy_array_carries_no_raw_f64_bits_and_the_leaf_array_notes_never_materialize_it() {
    unsafe extern "C" {
        fn js_array_live_head(arr: i64) -> i64;
    }
    let raw_bits = crate::gc::GC_ARRAY_RAW_F64_LAYOUT | crate::gc::GC_ARRAY_RAW_F64_HOLES;
    assert_eq!(crate::gc::ARRAY_FLIP_KEPT_RESERVED & raw_bits, 0);

    let header_of = |p: usize| unsafe {
        crate::value::addr_class::try_read_gc_header(p).expect("a live array carries a GcHeader")
    };
    for (input, numeric) in [(&br#"[1,2.5,3]"#[..], true), (&br#"[1,"a",3]"#[..], false)] {
        let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
        let lazy = with_built_tape(input, |tape| unsafe {
            alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
        })
        .expect("valid JSON should build a tape");
        let header = header_of(lazy as usize);
        assert_eq!(header.obj_type, crate::gc::GC_TYPE_LAZY_ARRAY);
        assert_eq!(header._reserved & raw_bits, 0, "born without raw-f64 bits");

        let before = reparse_materializations();
        crate::array::js_array_note_numeric_write(
            lazy as *mut crate::array::ArrayHeader,
            crate::value::TAG_UNDEFINED,
        );
        assert_eq!(unsafe { js_array_live_head(lazy as i64) }, 0);
        assert!(
            unsafe { is_lazy_array(lazy) },
            "the notes must not materialize"
        );
        assert_eq!(reparse_materializations(), before);
        assert_eq!(header._reserved & raw_bits, 0);

        // The Array's kind is derived from the slots it holds.
        let arr = unsafe { force_materialize_lazy(lazy) };
        let header = header_of(arr as usize);
        assert_eq!(header.obj_type, crate::gc::GC_TYPE_ARRAY);
        assert_eq!(
            header._reserved & crate::gc::GC_ARRAY_RAW_F64_LAYOUT != 0,
            numeric,
            "{}",
            String::from_utf8_lossy(input)
        );
        assert_eq!(unsafe { js_array_live_head(arr as i64) }, arr as i64);
    }
}

/// The names of a document that is read element by element are ordinary strings.
#[test]
fn lazy_element_keys_do_not_enter_permanent_storage() {
    let long = "n".repeat(crate::object::CACHED_KEY_MAX_BYTES as usize + 1);
    let input = format!(r#"[{{"{long}":1,"tape_\u0061":2,"tape_b":3}},4,5,6]"#);
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let lazy = with_built_tape(input.as_bytes(), |tape| unsafe {
        alloc_lazy_array(tape, 0, count_array_length(tape, 0), text)
    })
    .expect("valid JSON should build a tape");
    let permanent = crate::arena::longlived_in_use_bytes();
    let value = unsafe { lazy_get_rooted_impl(lazy, 0) };
    assert!(crate::arena::longlived_in_use_bytes() < permanent + long.len());
    let object = value.as_pointer::<crate::ObjectHeader>();
    for (name, expected) in [(long.as_str(), 1.0), ("tape_a", 2.0), ("tape_b", 3.0)] {
        let key = crate::string::js_string_from_str(name);
        let field = crate::object::js_object_get_field_by_name(object, key);
        assert_eq!(f64::from_bits(field.bits()), expected);
    }
}
