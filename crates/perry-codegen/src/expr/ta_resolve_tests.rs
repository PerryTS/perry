//! The lifetime proof of R-TA-RESOLVE-ONCE on hand-made bodies. What the
//! compiler emits for whole programs, and what a run without the uses does,
//! is checked in `perry`'s `page_functions` test.
use super::prove;
use crate::block::{LlBlock, RegCounter};
use crate::types::{DOUBLE, I1, I64};
use std::rc::Rc;

const HOME: &str = "%home";
const DATA: &str = "%data";

struct Body {
    counter: Rc<RegCounter>,
    blocks: Vec<LlBlock>,
}

impl Body {
    fn new() -> Self {
        Body {
            counter: Rc::new(RegCounter::new()),
            blocks: Vec::new(),
        }
    }

    /// A block whose calls keep the array alive (`kept`) or do not.
    fn block(&mut self, label: &str, kept: bool, fill: impl FnOnce(&mut LlBlock)) {
        // The slots are the counter's, so a call without a use gets its own.
        let counter = if kept {
            self.counter.retain_byte_owner_root_slot(HOME);
            self.counter.clone()
        } else {
            Rc::new(RegCounter::new())
        };
        let mut block = LlBlock::new(label, counter);
        fill(&mut block);
        self.blocks.push(block);
    }

    fn prove(&self) -> Result<(), String> {
        prove(&self.blocks, &self.counter, HOME, DATA)
    }
}

/// The base computed from the array.
fn set(b: &mut LlBlock) {
    b.store(I64, "%base", DATA);
}

fn read(b: &mut LlBlock) {
    b.load(I64, DATA);
}

fn call(b: &mut LlBlock) {
    b.call(DOUBLE, "collecting_callee", &[]);
}

#[test]
fn a_use_behind_every_call_is_enough() {
    let mut body = Body::new();
    body.block("entry", true, |b| {
        set(b);
        read(b);
        call(b);
        read(b);
        b.br("loop");
    });
    body.block("loop", true, |b| {
        read(b);
        call(b);
        b.br("loop");
    });
    body.prove().unwrap();
}

/// A loop without an exit: the read is behind the call of the turn before.
#[test]
fn a_loop_whose_call_keeps_nothing_is_refused() {
    let mut body = Body::new();
    body.block("entry", true, |b| {
        set(b);
        b.br("loop");
    });
    body.block("loop", false, |b| {
        read(b);
        call(b);
        b.br("loop");
    });
    assert!(body.prove().unwrap_err().contains("loop"));
}

/// The read stands blocks behind the call, on one side of a branch.
#[test]
fn a_read_on_one_path_behind_a_bare_call_is_refused() {
    let mut body = Body::new();
    body.block("entry", false, |b| {
        set(b);
        call(b);
        b.cond_br("%c", "left", "right");
    });
    body.block("left", true, |b| b.br("end"));
    body.block("right", true, |b| {
        call(b);
        b.br("end");
    });
    body.block("end", true, read);
    assert!(body.prove().unwrap_err().contains("end"));
}

#[test]
fn a_bare_call_behind_the_last_read_is_allowed() {
    let mut body = Body::new();
    body.block("entry", false, |b| {
        set(b);
        read(b);
        call(b);
        b.ret(DOUBLE, "0.0");
    });
    body.prove().unwrap();
}

/// A call that never returns owes nothing, and one that cannot collect none.
#[test]
fn calls_that_owe_no_use() {
    let mut body = Body::new();
    body.block("entry", false, |b| {
        set(b);
        b.call_void("js_shadow_slot_set", &[]);
        read(b);
        b.cond_br("%c", "throws", "end");
    });
    body.block("throws", false, |b| {
        call(b);
        b.unreachable();
    });
    body.block("end", true, read);
    body.prove().unwrap();
}

/// Another array's use is none, and neither is a raw call line's.
#[test]
fn a_use_of_another_array_does_not_count() {
    let mut body = Body::new();
    body.block("entry", false, |b| {
        set(b);
        call(b);
        let other = b.load(DOUBLE, "%other");
        let bits = b.bitcast_double_to_i64(&other);
        b.emit_raw(format!(
            "call void asm sideeffect \"\", \"r\"(i64 {bits}) readnone \"gc-leaf-function\""
        ));
        read(b);
    });
    assert!(body.prove().is_err());
    let mut body = Body::new();
    body.block("entry", true, |b| {
        set(b);
        b.emit_raw("  call void @js_gc_collect()");
        read(b);
        b.icmp_eq(I1, "true", "true");
    });
    assert!(body.prove().is_err());
}

/// What ran before the array was resolved owes nothing.
#[test]
fn a_call_before_the_base_is_computed_is_allowed() {
    let mut body = Body::new();
    body.block("entry", false, |b| {
        call(b);
        b.store(I64, "%base", DATA);
        read(b);
    });
    body.prove().unwrap();
}

/// What the array was before the call, in a register, is no root behind it.
#[test]
fn a_use_of_a_register_from_before_the_call_does_not_count() {
    for behind in [false, true] {
        let mut body = Body::new();
        body.block("entry", false, |b| {
            set(b);
            let keep = |b: &mut LlBlock, bits: &str| {
                b.emit_raw(format!(
                    "call void asm sideeffect \"\", \"r\"(i64 {bits}) readnone \"gc-leaf-function\""
                ));
            };
            let old = b.load(DOUBLE, HOME);
            let bits = b.bitcast_double_to_i64(&old);
            call(b);
            keep(b, &bits);
            if behind {
                let new = b.load(DOUBLE, HOME);
                let bits = b.bitcast_double_to_i64(&new);
                keep(b, &bits);
            }
            read(b);
        });
        assert_eq!(body.prove().is_ok(), behind);
    }
}

/// `a[i] = f()`: the address was made before the call and is used behind it.
#[test]
fn an_address_from_before_a_bare_call_is_refused() {
    for kept in [false, true] {
        let mut body = Body::new();
        body.block("entry", kept, |b| {
            set(b);
            let base = b.load(I64, DATA);
            let at = b.add(I64, &base, "8");
            let at = b.inttoptr(I64, &at);
            call(b);
            b.store(I64, "0", &at);
        });
        assert_eq!(body.prove().is_ok(), kept);
        // The same through a slot of a loop's own.
        let mut body = Body::new();
        body.block("entry", kept, |b| {
            set(b);
            let base = b.load(I64, DATA);
            b.store(I64, &base, "%held");
            call(b);
            b.br("next");
        });
        body.block("next", kept, |b| {
            let base = b.load(I64, "%held");
            let at = b.inttoptr(I64, &base);
            b.load(I64, &at);
        });
        assert_eq!(body.prove().is_ok(), kept);
    }
}

/// A loaded element is no address: it may be used behind a call.
#[test]
fn an_element_from_before_a_bare_call_is_allowed() {
    let mut body = Body::new();
    body.block("entry", false, |b| {
        set(b);
        let base = b.load(I64, DATA);
        let at = b.inttoptr(I64, &base);
        let element = b.load(I64, &at);
        call(b);
        b.add(I64, &element, "1");
    });
    body.prove().unwrap();
}

/// The base is computed on one of two paths, or not at all.
#[test]
fn a_base_that_may_not_be_computed_is_refused() {
    for both in [false, true] {
        let mut body = Body::new();
        body.block("entry", true, |b| {
            b.store(I64, "0", DATA);
            b.cond_br("%c", "left", "right");
        });
        body.block("left", true, |b| {
            set(b);
            b.br("end");
        });
        body.block("right", true, |b| {
            if both {
                set(b);
            }
            b.br("end");
        });
        body.block("end", true, read);
        assert_eq!(body.prove().is_ok(), both);
    }
}

/// A declaration in a loop: the binding is written again on every turn, and
/// the base of the turn before is not the new array's.
#[test]
fn a_base_from_before_a_write_of_the_binding_is_refused() {
    for early in [false, true] {
        let mut body = Body::new();
        body.block("entry", true, |b| {
            set(b);
            b.br("loop");
        });
        body.block("loop", true, |b| {
            b.store(DOUBLE, "%fresh", HOME);
            if early {
                read(b);
            }
            set(b);
            read(b);
            b.br("loop");
        });
        assert_eq!(body.prove().is_ok(), !early);
    }
}

/// Two calls, and the use of the first on one path only.
#[test]
fn a_loop_whose_back_edge_carries_the_call_is_refused() {
    let mut body = Body::new();
    body.block("entry", true, |b| {
        set(b);
        b.br("head");
    });
    body.block("head", true, |b| {
        read(b);
        b.cond_br("%c", "kept", "bare");
    });
    body.block("kept", true, |b| {
        call(b);
        b.br("head");
    });
    body.block("bare", false, |b| {
        call(b);
        b.br("head");
    });
    assert!(body.prove().unwrap_err().contains("head"));
}

/// Whatever the proof refuses holds once the accesses compute the base.
#[test]
fn a_binding_given_back_is_proven() {
    let mut line = Body::new();
    line.block("entry", false, |b| {
        call(b);
        let base = b.load(I64, DATA);
        let at = b.inttoptr(I64, &base);
        call(b);
        b.load(I64, &at);
        b.ret(DOUBLE, "0.0");
    });
    let mut turn = Body::new();
    turn.block("entry", false, |b| b.br("loop"));
    turn.block("loop", false, |b| {
        read(b);
        call(b);
        b.br("loop");
    });
    for mut body in [line, turn] {
        assert!(body.prove().is_err());
        for block in &mut body.blocks {
            super::give_back(block, &resolved());
        }
        body.prove().unwrap();
    }
}

/// An `invoke` ends its LLVM block: what stands behind it goes behind the
/// label of the edge that returns.
#[test]
fn a_binding_given_back_is_used_behind_the_label_of_an_invoke() {
    let mut body = Body::new();
    body.block("entry", false, |b| {
        set(b);
        b.emit_raw("  %x = invoke double @collecting_callee() to label %back unwind label %pad");
        // As `emit_inline_label` puts it.
        let label = crate::inst::LlInst::Raw("back:".to_owned());
        b.insts_mut().push(label);
        read(b);
        b.ret(DOUBLE, "0.0");
    });
    assert!(body.prove().is_err());
    let r = resolved();
    super::give_back(&mut body.blocks[0], &r);
    body.prove().unwrap();
    let mut text = String::new();
    for inst in body.blocks[0].insts() {
        inst.render_into(&mut text);
        text.push('\n');
    }
    assert!(text.contains("unwind label %pad\nback:\n"), "{text}");
    let behind = text.split("back:").nth(1).expect("the label");
    assert!(behind.contains("asm sideeffect"), "{text}");
}

/// A form of address nobody has written down is followed all the same; an
/// element, a comparison and a number a call gives are none.
#[test]
fn an_unknown_result_of_the_base_is_an_address() {
    for (line, address) in [
        ("%x = call i64 @llvm.umax.i64(i64 %at, i64 8)", true),
        ("%x = call ptr @llvm.ptrmask.p0.i64(ptr %at, i64 -8)", true),
        ("%x = addrspacecast ptr %at to ptr addrspace(1)", true),
        ("%x = getelementptr i8, ptr %at, i64 -8", true),
        ("%x = getelementptr nusw i8, ptr %at, i64 -8", true),
        ("%x = load i64, ptr %at", false),
        ("%x = icmp eq ptr %at, null", false),
        ("%x = call double @llvm.floor.f64(ptr %at)", false),
    ] {
        let mut body = Body::new();
        body.block("entry", false, |b| {
            set(b);
            b.emit_raw(format!("  %at = load i64, ptr {DATA}"));
            b.emit_raw(format!("  {line}"));
            call(b);
            b.emit_raw("  %y = freeze i64 %x");
        });
        assert_eq!(body.prove().is_err(), address, "{line}");
    }
}

fn resolved() -> super::Resolved {
    super::Resolved {
        kind: 0,
        home: HOME.to_owned(),
        len_slot: "%len".to_owned(),
        data_slot: DATA.to_owned(),
        native: None,
    }
}
