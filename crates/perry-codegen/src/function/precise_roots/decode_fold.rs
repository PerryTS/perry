//! One `add` for a root reload that only derives an interior address.
//!
//! An `i64` root home holds a raw GC pointer in codegen's view, and the
//! lowering in the parent module stores it as a JSValue word at rest:
//! `or value, POINTER_TAG` on the way in, `and word, POINTER_MASK` on every
//! reload. Most reloads of such a home exist only to address a field of the
//! object — a scope object's binding slot, a closure's capture word — so the
//! decoded value has exactly one use, `add decoded, C`, which then feeds an
//! `inttoptr`.
//!
//! For a word the store side produced, `word = POINTER_TAG + addr` (the tag
//! and the 48-bit address occupy disjoint bits), so
//! `(word & POINTER_MASK) + C == word + (C - POINTER_TAG)` in wrapping `i64`
//! arithmetic. The decode and the displacement are therefore one `add` with
//! the tag folded into the constant: the same address, one instruction
//! instead of two, at every such site.
//!
//! Only a decode whose single use is the immediately following constant
//! `add` is fused. Any other use — a null test, a write-barrier parent, a
//! re-encode, a second address — keeps the masked value, so the fusion never
//! changes what a value that is still observed as a pointer looks like. A
//! null home has no object to address; deriving a field address from it is
//! already invalid before this fusion.

use super::super::ir_line::{Body, Line, Name, Op};

/// The constant the parent lowering masks every `i64`-home reload with.
const DECODE_MASK: i64 = 281_474_976_710_655;

/// `%r` when `line` is the parent lowering's reload decode
/// `%r = and i64 %r.rs4o, 281474976710655`.
fn decode_result(body: &Body, line: &Line) -> Option<Name> {
    let Op::And {
        lhs,
        rhs: DECODE_MASK,
    } = line.op
    else {
        return None;
    };
    let result = line.result?;
    (body.name(lhs).strip_suffix(".rs4o") == Some(body.name(result))).then_some(result)
}

/// Fuse each single-use reload decode into the constant `add` that follows
/// it. Linear in the function text: one pass names the decodes, one counts
/// the mentions, one rewrites.
pub(super) fn fuse_reload_decode_offsets(body: &mut Body) {
    let tag = crate::nanbox::POINTER_TAG as i64;
    // `(line of the decode, its word, the add's result, the fused offset)`.
    let mut fused: Vec<(usize, Name, Name, i64)> = Vec::new();
    let mut mentions: Option<Vec<u32>> = None;
    for (i, pair) in body.lines().windows(2).enumerate() {
        let Some(decoded) = decode_result(body, &pair[0]) else {
            continue;
        };
        let (Op::And { lhs: word, .. }, Op::Add { lhs, rhs }, Some(result)) =
            (pair[0].op, pair[1].op, pair[1].result)
        else {
            continue;
        };
        // Two mentions: the decode's own definition and its one use.
        let mentions = mentions.get_or_insert_with(|| super::count_mentions(body));
        if lhs == decoded && mentions[decoded.index()] == 2 {
            fused.push((i, word, result, rhs.wrapping_sub(tag)));
        }
    }
    if fused.is_empty() {
        return;
    }
    let mut next = fused.into_iter().peekable();
    let mut skip = None;
    body.rewrite(|out, i, line| {
        if skip == Some(i) {
            return;
        }
        let Some((_, word, result, offset)) = next.next_if(|fused| fused.0 == i) else {
            return out.keep(line);
        };
        let body = out.body();
        let text = format!(
            "  %{} = add i64 %{}, {offset}\n",
            body.name(result),
            body.name(word)
        );
        out.push(&text);
        skip = Some(i + 1);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fuse_reload_decode_offsets(ir: &str) -> String {
        let mut body = Body::parse(ir.to_string());
        super::fuse_reload_decode_offsets(&mut body);
        body.into_text()
    }

    #[test]
    fn decode_mask_is_the_pointer_mask() {
        assert_eq!(DECODE_MASK as u64, crate::nanbox::POINTER_MASK);
    }

    /// The fused constant addresses the same byte as mask-then-add for every
    /// word the store side can produce.
    #[test]
    fn fused_offset_addresses_the_same_field() {
        let tag = crate::nanbox::POINTER_TAG;
        for addr in [
            0x1000u64,
            0x7f12_3456_7890,
            crate::nanbox::POINTER_MASK & !7,
        ] {
            for offset in [0i64, 8, 944, 474_256] {
                let word = addr | tag;
                let masked = (word & crate::nanbox::POINTER_MASK).wrapping_add(offset as u64);
                let fused = word.wrapping_add(offset.wrapping_sub(tag as i64) as u64);
                assert_eq!(masked, fused, "addr {addr:#x} offset {offset}");
            }
        }
    }

    const SINGLE_USE: &str = "  %r1.rs4p = load ptr addrspace(1), ptr %s\n  %r1.rs4i = ptrtoint ptr addrspace(1) %r1.rs4p to i64\n  %r1.rs4o = call i64 asm \"\", \"=r,0\"(i64 %r1.rs4i) \"gc-leaf-function\"\n  %r1 = and i64 %r1.rs4o, 281474976710655\n  %r2 = add i64 %r1, 944\n  %r3 = inttoptr i64 %r2 to ptr\n";

    #[test]
    fn a_single_use_decode_joins_its_offset() {
        let fused = fuse_reload_decode_offsets(SINGLE_USE);
        let expected = 944i64.wrapping_sub(crate::nanbox::POINTER_TAG as i64);
        assert!(
            fused.contains(&format!("  %r2 = add i64 %r1.rs4o, {expected}\n")),
            "{fused}"
        );
        assert!(!fused.contains(" = and i64 "), "{fused}");
        assert!(fused.contains("%r3 = inttoptr i64 %r2 to ptr"), "{fused}");
    }

    /// A decode that is also observed as a pointer (here the write-barrier
    /// parent) keeps its mask, and so does one whose use is not an offset.
    #[test]
    fn a_decode_with_another_use_keeps_its_mask() {
        let shared = format!("{SINGLE_USE}  call void @js_write_barrier(i64 %r1, i64 %v)\n");
        assert_eq!(fuse_reload_decode_offsets(&shared), shared);
        let test = SINGLE_USE.replace("%r2 = add i64 %r1, 944", "%r2 = icmp eq i64 %r1, 0");
        assert_eq!(fuse_reload_decode_offsets(&test), test);
        let register = SINGLE_USE.replace("add i64 %r1, 944", "add i64 %r1, %k");
        assert_eq!(fuse_reload_decode_offsets(&register), register);
    }
}
