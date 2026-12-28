//! The fused receiver test: "is this NaN-box a heap object pointer?" as ONE
//! unsigned range compare, shared by every inline property read and write
//! guard.
//!
//! A property access may dereference its receiver only when the value is
//! POINTER-tagged (`bits >> 48 == 0x7FFD`) AND its 48-bit payload lies above
//! the native-registry handle band (`payload > 0x1F_FFFF`: small ids that
//! native modules hand out as POINTER-tagged values and that are not
//! addresses). Spelled as two tests that is six instructions on x86-64 —
//! `xor`/`mov`/`shr $48`/`jne` and `cmp $0x1fffff`/`jbe` — on every hit of every
//! read.
//!
//! The two tests are one range:
//!
//! ```text
//! t = bits - (POINTER_TAG | 0x20_0000)
//! t <u 2^48 - 0x20_0000     <=>     tag == 0x7FFD  &&  payload >= 0x20_0000
//! ```
//!
//! A higher tag leaves `t >= 2^48`; a lower tag, a small handle or a plain
//! double wraps `t` past `2^63`. Both fail the one compare, so it is exact —
//! [`tests::fused_test_equals_tag_and_handle_band_predicate`] checks every one
//! of the 65,536 tags against every payload boundary. On the pointer edge the
//! handle is `t + 0x20_0000`, and a load at a fixed offset from the handle is
//! a load at `offset + 0x20_0000` from `t` ([`emit_field_ptr`]), so the
//! handle itself need never be materialised on a hit path.
//!
//! #11161 introduced this compare for the class-field read route; this module
//! is where every route takes it from, so no two guards carry their own copy
//! of the constants.

use crate::block::LlBlock;
use crate::types::{I8, I32, I64};

/// Payloads below this are native-registry handles, never heap cells
/// (`js_native_call_method`'s small-handle test, `addr_class::HANDLE_BAND_MAX`).
pub(crate) const HANDLE_FLOOR: u64 = crate::runtime_abi::RECEIVER_HANDLE_FLOOR as u64;
/// `POINTER_TAG | HANDLE_FLOOR`: subtracting it maps exactly the heap-object
/// receivers onto `[0, RECEIVER_SPAN)`.
pub(crate) const RECEIVER_BIAS: u64 = crate::nanbox::POINTER_TAG | HANDLE_FLOOR;
/// `2^48 - HANDLE_FLOOR`.
pub(crate) const RECEIVER_SPAN: u64 = (1u64 << 48) - HANDLE_FLOOR;

const _: () = assert!(RECEIVER_BIAS == 0x7FFD_0000_0020_0000);
const _: () = assert!(RECEIVER_SPAN == 0x0000_FFFF_FFE0_0000);

/// The span of the guards that keep the runtime's `is_valid_obj_ptr` ceiling
/// (#7396): the target's heap address bound less [`HANDLE_FLOOR`]. The bound
/// is the target's, not 2^47: Linux-family AArch64 maps user memory in the
/// whole low 48-bit range, and a fixed 2^47 there sends every array above it
/// to the runtime call.
pub(crate) fn store_span(target_triple: &str) -> u64 {
    crate::target_layout::heap_addr_upper_bound_exclusive(target_triple) - HANDLE_FLOOR
}

// Format LLVM decimal operands at compile time from the shared constants.
const fn decimal_len(mut value: u64) -> usize {
    let mut len = 1;
    while value >= 10 {
        value /= 10;
        len += 1;
    }
    len
}

const fn decimal_bytes<const N: usize>(mut value: u64) -> [u8; N] {
    let mut bytes = [b'0'; N];
    let mut i = N;
    while i > 0 {
        i -= 1;
        bytes[i] = b'0' + (value % 10) as u8;
        value /= 10;
    }
    bytes
}

macro_rules! decimal_literal {
    ($value:expr_2021) => {{
        const BYTES: [u8; decimal_len($value)] = decimal_bytes($value);
        match std::str::from_utf8(&BYTES) {
            Ok(literal) => literal,
            Err(_) => panic!("decimal formatter emitted non-ASCII"),
        }
    }};
}

/// The handle floor and its derived LLVM operands have no independent spelling.
pub(crate) const HANDLE_FLOOR_LITERAL: &str = decimal_literal!(HANDLE_FLOOR);
pub(crate) const HANDLE_BAND_TOP_LITERAL: &str = decimal_literal!(HANDLE_FLOOR - 1);
pub(crate) const RECEIVER_BIAS_LITERAL: &str = decimal_literal!(RECEIVER_BIAS);
pub(crate) const RECEIVER_SPAN_LITERAL: &str = decimal_literal!(RECEIVER_SPAN);

/// The receiver test's two outputs: the biased value (`bits - RECEIVER_BIAS`)
/// every address on the pointer edge is derived from, and the `i1` that is
/// true exactly for a heap-object receiver.
pub(crate) struct FusedReceiver {
    pub(crate) biased: String,
    pub(crate) is_object_pointer: String,
}

/// Emit the fused receiver test on a receiver's raw bits, in the current
/// block. The caller branches on `is_object_pointer`; nothing on the pointer
/// edge may be addressed except through [`emit_handle`] or [`emit_field_ptr`].
pub(crate) fn emit_fused_receiver_test(blk: &mut LlBlock, bits: &str) -> FusedReceiver {
    let biased = blk.sub(I64, bits, &(RECEIVER_BIAS as i64).to_string());
    let is_object_pointer = blk.icmp_ult(I64, &biased, &(RECEIVER_SPAN as i64).to_string());
    FusedReceiver {
        biased,
        is_object_pointer,
    }
}

/// The receiver's handle (its 48-bit payload) from the biased value: on the
/// pointer edge `biased + HANDLE_FLOOR == bits ^ POINTER_TAG == bits &
/// POINTER_MASK`. Off it the value is meaningless and must not be addressed.
pub(crate) fn emit_handle(blk: &mut LlBlock, biased: &str) -> String {
    blk.add(I64, biased, &HANDLE_FLOOR.to_string())
}

/// A pointer to `handle + offset`, addressed from the biased value so the
/// `+ HANDLE_FLOOR` folds into the load's displacement instead of costing an
/// `add`/`lea` on the hit path. `offset` may be negative (GC header fields).
pub(crate) fn emit_field_ptr(blk: &mut LlBlock, biased: &str, offset: i64) -> String {
    let base = blk.inttoptr(I64, biased);
    let disp = (HANDLE_FLOOR as i64 + offset).to_string();
    blk.gep(I8, &base, &[(I64, &disp)])
}

/// The inline routes the admission census counts. **Must match
/// `RECV_ROUTE_NAMES` in perry-runtime's `hot_diag.rs`.**
#[derive(Clone, Copy)]
pub(crate) enum Route {
    /// A generic read (any key but `.length`) that passed the receiver test.
    Generic = 0,
    /// ...and was served by the compact MRU word. No longer emitted: reads
    /// hold no site words (object model step 5). The number stays reserved:
    /// it indexes `RECV_ROUTE_NAMES`.
    #[allow(dead_code)]
    GenericMruHit = 1,
    /// ...and was served by one of the polymorphic ways. No longer emitted:
    /// the ways are read by the runtime's miss entry (first-read D3). The
    /// number stays reserved: it indexes `RECV_ROUTE_NAMES`.
    #[allow(dead_code)]
    GenericWayHit = 2,
    /// A read region's receiver test passed. Never emitted; the number stays reserved: it
    /// indexes `RECV_ROUTE_NAMES`.
    #[allow(dead_code)]
    Region = 3,
    /// A class-field read guard's receiver test passed.
    ClassRead = 4,
    /// A class-field write guard's receiver test passed. No longer emitted:
    /// a class-field store is the static-key store site (#12483). The number
    /// stays reserved: it indexes `RECV_ROUTE_NAMES`.
    #[allow(dead_code)]
    ClassWrite = 5,
    /// Reserved: presence validation now belongs to the shared runtime exit.
    #[allow(dead_code)]
    InPresence = 6,
    /// The cached field-index early return's receiver test passed. No longer
    /// emitted (object model step 5); the number stays reserved.
    #[allow(dead_code)]
    CachedFieldIndex = 7,
    /// A generic read served from the receiver's SPILL buffer by the compact
    /// word's flipped entry (S5). No longer emitted: the runtime's miss entry
    /// serves it (first-read D3). The number stays reserved, as above.
    #[allow(dead_code)]
    GenericSpillHit = 8,
    // 9 and 10 are runtime-counted (`hot_diag::RT_ROUTE_*`).
    /// Step 4b (#10884): a loop/body region's guard ran (loop entry, or one
    /// body-region iteration).
    RloopGuard = 11,
    /// ...and its word was not retired, so the receiver was tested.
    RloopOpen = 12,
    /// A loop region's preheader chose the split loop (guard passed).
    RloopSplit = 13,
    /// ...or the plain loop (guard failed).
    RloopPlain = 14,
    /// One iteration of F-body.
    RloopF = 15,
    /// One iteration of G-body inside a split loop / body region.
    RloopG = 16,
    /// A latch re-check ran (dirty flag set, or `Recheck::Always`).
    RloopRecheck = 17,
    /// One bare access (read, store, or fact-tree leaf) executed.
    RloopBare = 18,
    // 19..=27 are runtime-counted (`hot_diag::RT_ROUTE_RLOOP_*`).
    /// A region guard's STATIC supplier matched (DESIGN §4.1): the receiver
    /// carries the driver's static id, so the region ran with no word.
    RloopStatic = 28,
    /// One F-body iteration whose exact chosen supplier guarantees at least
    /// one F64 region key (P7 acceptance census).
    RloopFRep = 34,
}

/// `PERRY_RECV_ROUTE_COUNT=1` at COMPILE time: emit one
/// `js_recv_route_note(route)` call per route execution. A census-only build
/// knob; unset (the default), nothing is emitted and the routes are
/// byte-identical.
pub(crate) fn route_census_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_RECV_ROUTE_COUNT").is_ok_and(|v| v.trim() == "1"))
}

/// Count one execution of `route` in the current block (census builds only).
pub(crate) fn emit_route_note(blk: &mut LlBlock, route: Route) {
    if route_census_enabled() {
        blk.call_void("js_recv_route_note", &[(I32, &(route as u32).to_string())]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The predicate the two-test form spelled out.
    fn tag_and_handle_band(bits: u64) -> bool {
        (bits >> 48) == 0x7FFD && (bits & 0x0000_FFFF_FFFF_FFFF) >= HANDLE_FLOOR
    }

    /// The emitted form.
    fn fused(bits: u64) -> bool {
        bits.wrapping_sub(RECEIVER_BIAS) < RECEIVER_SPAN
    }

    /// The fused compare admits EXACTLY the receivers the tag test plus the
    /// small-handle test admitted: every tag (all 65,536 of them, so every
    /// NaN-box tag and every plain-double exponent pattern), each against the
    /// payload boundaries a one-off in either constant would move — zero, the
    /// top of the handle band and the first address above it, and the top of
    /// the 48-bit payload.
    #[test]
    fn fused_test_equals_tag_and_handle_band_predicate() {
        let payloads = [
            0u64,
            1,
            HANDLE_FLOOR - 2,
            HANDLE_FLOOR - 1,
            HANDLE_FLOOR,
            HANDLE_FLOOR + 1,
            0x7F12_3456_7890,
            0x0000_8000_0000_0000,
            0x0000_FFFF_FFFF_FFFE,
            0x0000_FFFF_FFFF_FFFF,
        ];
        let mut admitted = 0u32;
        for tag in 0u64..=0xFFFF {
            for payload in payloads {
                let bits = (tag << 48) | payload;
                assert_eq!(
                    fused(bits),
                    tag_and_handle_band(bits),
                    "tag {tag:#06x} payload {payload:#x}: the fused test disagrees"
                );
                admitted += u32::from(fused(bits));
            }
        }
        // Only the POINTER tag with a payload at or above the floor: six of
        // the payloads above, under exactly one tag. A test that admitted
        // nothing would pass the equality above for a broken predicate pair.
        assert_eq!(admitted, 6);
    }

    /// On the pointer edge the handle derived from the biased value is the
    /// payload, i.e. what `bits ^ POINTER_TAG` and `bits & POINTER_MASK`
    /// produced — at the floor, in the middle and at the top of the range.
    #[test]
    fn handle_from_the_biased_value_is_the_payload() {
        for payload in [HANDLE_FLOOR, 0x7F12_3456_7890, 0x0000_FFFF_FFFF_FFFF] {
            let bits = crate::nanbox::POINTER_TAG | payload;
            let biased = bits.wrapping_sub(RECEIVER_BIAS);
            assert!(biased < RECEIVER_SPAN);
            assert_eq!(biased + HANDLE_FLOOR, payload);
            assert_eq!(biased + HANDLE_FLOOR, bits ^ crate::nanbox::POINTER_TAG);
        }
    }

    /// The biased value is `bits - (POINTER_TAG | HANDLE_FLOOR)`; the only
    /// way back to an address is [`emit_handle`] / [`emit_field_ptr`], which
    /// add the same floor. An emitter that offsets a biased value by a literal
    /// of its own has hand-typed the floor, and goes wrong the day the floor
    /// moves: it reads the ShapeId word at the wrong address, a SIGSEGV when that page is
    /// unmapped and a passed brand check when it holds a matching ShapeId.
    #[test]
    fn no_emitter_offsets_a_biased_value_by_a_literal() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root];
        let mut offenders = Vec::new();
        let mut scanned = 0usize;
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                scanned += 1;
                for (n, line) in text.lines().enumerate() {
                    let compact: String = line.split_whitespace().collect();
                    for op in ["add(I64,&biased", "sub(I64,&biased", "or(I64,&biased"] {
                        if let Some(at) = compact.find(op) {
                            let rest = &compact[at + op.len()..];
                            // `&biased,"<digits>"` or `&biased_x,"<digits>"`
                            let rest = rest.trim_start_matches(|c: char| {
                                c == '_' || c.is_ascii_alphanumeric()
                            });
                            if let Some(lit) = rest.strip_prefix(",\"") {
                                if lit.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
                                    offenders.push(format!(
                                        "{}:{}: {}",
                                        path.display(),
                                        n + 1,
                                        line.trim()
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(
            scanned > 100,
            "the scan must have read the codegen sources ({scanned} files)"
        );
        assert!(
            offenders.is_empty(),
            "a biased receiver value is offset by a hand-typed literal; derive the address with \
             receiver_range::emit_handle / emit_field_ptr:\n{}",
            offenders.join("\n")
        );
    }

    #[test]
    fn store_span_follows_the_target_heap_bound() {
        let low_47 = (1u64 << 47) - HANDLE_FLOOR;
        for triple in [
            "x86_64-unknown-linux-gnu",
            "x86_64-linux-android",
            "x86_64-pc-windows-msvc",
            "aarch64-apple-darwin",
            "aarch64-apple-ios",
            "aarch64-unknown-linux-ohos",
        ] {
            assert_eq!(store_span(triple), low_47, "{triple}");
        }
        for triple in [
            "aarch64-unknown-linux-gnu",
            "aarch64-unknown-linux-musl",
            "aarch64-linux-android",
        ] {
            assert_eq!(store_span(triple), RECEIVER_SPAN, "{triple}");
        }
    }

    #[test]
    fn emitted_literals_are_the_constants() {
        assert_eq!(RECEIVER_BIAS_LITERAL, (RECEIVER_BIAS as i64).to_string());
        assert_eq!(RECEIVER_SPAN_LITERAL, (RECEIVER_SPAN as i64).to_string());
        assert_eq!(HANDLE_FLOOR_LITERAL, HANDLE_FLOOR.to_string());
        assert_eq!(HANDLE_BAND_TOP_LITERAL, (HANDLE_FLOOR - 1).to_string());
    }
}
