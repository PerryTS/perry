use super::*;

unsafe fn s(text: &str) -> f64 {
    let p = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    boxed(p)
}

unsafe fn text(v: f64) -> String {
    let p = js_get_string_pointer_unified(v) as *const StringHeader;
    crate::string::string_as_str(p).to_string()
}

#[test]
fn pristine_string_entries_run_the_builtin_bodies() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let abcd = s("abcdef");
        assert_eq!(text(js_string_m_slice2(abcd, 1.0, 3.0)), "bc");
        assert_eq!(text(js_string_m_slice1(abcd, -2.0)), "ef");
        assert_eq!(text(js_string_m_slice2(abcd, 1.0, UNDEFINED)), "bcdef");
        assert_eq!(text(js_string_m_substring2(abcd, 3.0, 1.0)), "bc");
        assert_eq!(js_string_m_indexOf1(abcd, s("cd")), 2.0);
        assert_eq!(js_string_m_indexOf2(abcd, s("a"), 1.0), -1.0);
        assert_eq!(js_string_m_lastIndexOf1(abcd, s("f")), 5.0);
        assert_eq!(
            js_string_m_includes1(abcd, s("de")).to_bits(),
            JSValue::bool(true).bits()
        );
        assert_eq!(
            js_string_m_startsWith2(abcd, s("cd"), 2.0).to_bits(),
            JSValue::bool(true).bits()
        );
        assert_eq!(
            js_string_m_endsWith1(abcd, s("ef")).to_bits(),
            JSValue::bool(true).bits()
        );
        assert_eq!(js_string_m_charCodeAt1(abcd, 1.0), 98.0);
        assert!(js_string_m_charCodeAt1(abcd, 9.0).is_nan());
        assert_eq!(text(js_string_m_charAt0(abcd)), "a");
        assert_eq!(text(js_string_m_toUpperCase0(abcd)), "ABCDEF");
        assert_eq!(text(js_string_m_padStart2(s("7"), 3.0, s("0"))), "007");
        assert_eq!(text(js_string_m_padEnd1(s("7"), 3.0)), "7  ");
        assert_eq!(text(js_string_m_repeat1(s("ab"), 2.0)), "abab");
    }
}

#[test]
fn the_fast_path_admits_only_operands_that_need_no_allocation() {
    assert_eq!(number_index(1.5), Some(1));
    assert_eq!(number_index(f64::NAN), Some(0));
    assert_eq!(
        number_index(UNDEFINED),
        None,
        "undefined converts through ToNumber"
    );
    assert_eq!(
        number_index(crate::value::js_nanbox_pointer(0x1000_0000)),
        None
    );
    assert_eq!(
        number_index(f64::from_bits(crate::value::HANDLE_TAG | 7)),
        None,
        "a handle is not a number"
    );
    assert!(heap_string(crate::value::js_nanbox_pointer(0x1000_0000)).is_none());
}

#[test]
fn the_array_admission_reads_the_prototype_word_and_the_cell() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let arr = crate::array::js_array_alloc(4);
        let mut recv = crate::value::js_nanbox_pointer(arr as i64);
        assert!(
            array_admits(&mut recv, b"map", &mut []),
            "a plain array on a pristine realm"
        );
        let proto = crate::object::js_object_alloc(0, 1);
        crate::object::builtin_proto::seal_object(proto, BuiltinProto::Array);
        crate::agent_ptrs::publish_intrinsic_proto(BuiltinProto::Array as usize, proto);
        crate::object::store_object_field_slot(proto, 0, 1.0f64.to_bits());
        assert!(
            !array_admits(&mut recv, b"map", &mut []),
            "a modified Array.prototype"
        );
        assert_ne!(
            crate::array::PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED
                .load(std::sync::atomic::Ordering::Relaxed)
                & crate::array::ARRAY_METHODS_MODIFIED,
            0,
            "the inline push/pop admission byte mirrors the Array byte"
        );
        assert_eq!(
            crate::array::PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED
                .load(std::sync::atomic::Ordering::Relaxed)
                & crate::array::INDEX_INVALIDATED,
            0,
            "a method write leaves the index fast paths alone"
        );
        assert_ne!(
            crate::object::own_override::PERRY_OWN_NAMED_PROP_INSTALLED
                .load(std::sync::atomic::Ordering::Relaxed),
            0,
            "the own-override gate is armed for the predicate's answer"
        );
        assert_eq!(
            crate::object::own_override::js_receiver_may_own_named_method(
                recv,
                f64::from_bits(
                    crate::JSValue::string_ptr(crate::string::canonical_key(b"map")).bits()
                )
            ),
            1,
            "and the predicate answers for a receiver whose family was modified"
        );
    }
}

#[test]
fn an_own_named_property_denies_the_array_admission() {
    // `a.indexOf = f` stores into the array's named layout
    // (`ArrayHeader.named`) and sets no header bit, so the checked entry
    // `js_array_m_indexOf1` ran the builtin over the own method
    // (node-suite/globals/own-override-after-global-population: `a2.indexOf(2)` printed 1, node `own-indexOf:2`).
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let arr = crate::array::js_array_alloc(4);
        let mut recv = crate::value::js_nanbox_pointer(arr as i64);
        assert!(array_fast_admits(recv), "a plain array, no named layout");
        assert!(array_admits(&mut recv, b"indexOf", &mut []));
        let own = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
        let head = crate::array::array_named_property_set(
            arr,
            crate::string::canonical_key(b"indexOf"),
            own,
        );
        assert_eq!(
            head,
            crate::array::clean_arr_ptr_mut(arr),
            "no element moved"
        );
        let mut recv = crate::value::js_nanbox_pointer(head as i64);
        assert!(
            !array_fast_admits(recv),
            "an array with a named layout is not admitted inline"
        );
        assert!(
            !array_admits(&mut recv, b"indexOf", &mut []),
            "an own `indexOf` beats the builtin"
        );
        assert!(
            array_admits(&mut recv, b"map", &mut []),
            "a name the array does not own still runs the builtin"
        );
    }
}

#[test]
fn proxy_layout_never_proves_an_array_builtin() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let target = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
        let mut ordinary = crate::value::js_nanbox_pointer(
            target.get_raw_mut_ptr::<crate::array::ArrayHeader>() as i64,
        );
        assert!(array_admits(&mut ordinary, b"map", &mut []));
        let handler = crate::object::js_object_alloc(0, 0);
        let mut proxy = crate::proxy_hooks::proxy_new(
            crate::value::js_nanbox_pointer(
                target.get_raw_mut_ptr::<crate::array::ArrayHeader>() as i64
            ),
            crate::value::js_nanbox_pointer(handler as i64),
        );
        assert!(!array_fast_admits(proxy));
        assert!(!array_admits(&mut proxy, b"map", &mut []));
        assert!(!crate::object::builtin_proto::receiver_pristine(proxy));
        crate::proxy_hooks::proxy_revoke(proxy);
        assert!(!array_admits(&mut proxy, b"push", &mut []));
        assert!(!crate::object::builtin_proto::receiver_pristine(proxy));
    }
}

/// A program without objects converts its operands and runs the body again:
/// the answer is the one of the by-name path.
#[test]
fn converted_primitive_operands_answer_as_the_by_name_path() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let show = |v: f64| unsafe {
        if is_string(v) {
            text(v)
        } else {
            format!("{:x}", v.to_bits())
        }
    };
    unsafe {
        let recv = s("a1undefinedtrue1a");
        let null = f64::from_bits(crate::value::TAG_NULL);
        let yes = f64::from_bits(JSValue::bool(true).bits());
        let operands = [UNDEFINED, null, yes, 1.0, s("1"), s("2"), s("a"), s("true")];
        let bodies: [(&[u8], Body2); 9] = [
            (b"slice", js_string_b_slice2),
            (b"substring", js_string_b_substring2),
            (b"substr", js_string_b_substr2),
            (b"indexOf", js_string_b_indexOf2),
            (b"lastIndexOf", js_string_b_lastIndexOf2),
            (b"includes", js_string_b_includes2),
            (b"startsWith", js_string_b_startsWith2),
            (b"endsWith", js_string_b_endsWith2),
            (b"padStart", js_string_b_padStart2),
        ];
        for (name, body) in bodies {
            for a in operands {
                for b in operands {
                    let expected = string_by_name(recv, name, &[a, b]);
                    let (recv, [x, y]) = primitive_operands(recv, name, [a, b]);
                    assert_eq!(
                        show(body(recv, x, y)),
                        show(expected),
                        "{}({}, {})",
                        String::from_utf8_lossy(name),
                        show(a),
                        show(b)
                    );
                }
            }
        }
        let (end, [last, absent]) = primitive_operands(recv, b"endsWith", [s("1a"), UNDEFINED]);
        assert_eq!(
            js_string_b_endsWith2(end, last, absent).to_bits(),
            yes.to_bits()
        );
        let single: [(&[u8], Body1); 6] = [
            (b"charAt", js_string_b_charAt1),
            (b"charCodeAt", js_string_b_charCodeAt1),
            (b"codePointAt", js_string_b_codePointAt1),
            (b"at", js_string_b_at1),
            (b"concat", js_string_b_concat1),
            (b"localeCompare", js_string_b_localeCompare1),
        ];
        for (name, body) in single {
            for a in operands {
                let expected = string_by_name(recv, name, &[a]);
                let (recv, [x]) = primitive_operands(recv, name, [a]);
                let name = String::from_utf8_lossy(name);
                assert_eq!(show(body(recv, x)), show(expected), "{name}({})", show(a));
            }
        }
    }
}

/// A short ASCII operand is read where it is: it needs no heap header, and the
/// one it gets equals that of its heap copy.
#[test]
fn a_short_operand_takes_the_fast_path_without_an_allocation() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let short = |t: &str| f64::from_bits(JSValue::try_short_string(t.as_bytes()).unwrap().bits());
    unsafe {
        let recv = s("a?b=c/abcde");
        for t in ["", "?", "b=", "abcde"] {
            let mut room = ShortOperand::room();
            let (_, operand) = read_pair(recv, short(t), &mut room).expect(t);
            assert_eq!(operand, room.as_ptr().cast(), "{t}");
            let heap = crate::string::js_string_from_bytes(t.as_ptr(), t.len() as u32);
            let fields = |h: *const StringHeader| ((*h).utf16_len, (*h).byte_len, (*h).flags);
            assert_eq!(fields(operand), fields(heap), "{t}");
            assert_eq!(crate::string::string_as_str(operand), t);
        }
        for t in ["é", "日"] {
            assert!(read_pair(recv, short(t), &mut ShortOperand::room()).is_none());
        }
        assert_eq!(js_string_b_indexOf1(recv, short("?")), 1.0);
        assert_eq!(js_string_b_lastIndexOf1(recv, short("abcde")), 6.0);
    }
}
