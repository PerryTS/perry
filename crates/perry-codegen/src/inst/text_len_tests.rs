//! The counted length of an instruction is the length of its rendered line.
use super::*;

fn r(n: u32) -> String {
    format!("%r{n}")
}

fn every_shape() -> Vec<LlInst> {
    let args = |n: u32| (0..n).map(|i| ("i64", r(i))).collect::<Vec<_>>();
    let mut all = vec![
        LlInst::Raw("  %r1 = call double @f(double 1.0)".into()),
        LlInst::Bin {
            dst: r(1),
            op: "fadd",
            pre: "reassoc contract ",
            ty: "double",
            a: r(2),
            b: "0.5".into(),
        },
        LlInst::FNeg {
            dst: r(1),
            pre: "",
            a: r(2),
        },
        LlInst::Freeze {
            dst: r(1),
            ty: "i32",
            a: r(2),
        },
        LlInst::FCmp {
            dst: r(1),
            pred: "ogt".into(),
            ty: "float",
            a: r(2),
            b: r(3),
        },
        LlInst::ICmp {
            dst: r(1),
            pred: "eq",
            ty: "i64",
            a: r(2),
            b: "0".into(),
        },
        LlInst::Alloca {
            dst: r(1),
            ty: "double",
        },
        LlInst::Cast {
            dst: r(1),
            op: "bitcast",
            from: "i64",
            v: r(2),
            to: "double",
        },
        LlInst::Select {
            dst: r(1),
            cond_ty: "i1",
            cond: r(2),
            ty: "i32",
            a: r(3),
            b: r(4),
        },
        LlInst::AsmBarrier,
        LlInst::Ret {
            ty: "double",
            val: r(1),
        },
        LlInst::RetVoid,
        LlInst::Unreachable,
        LlInst::Phi {
            dst: r(1),
            ty: "double",
            pairs: vec![(r(2), "a.1".into()), ("0.0".into(), "b.22".into())],
        },
    ];
    for flavor in [
        LoadFlavor::Plain,
        LoadFlavor::Aligned(8),
        LoadFlavor::Volatile,
        LoadFlavor::AtomicMonotonic(16),
        LoadFlavor::AtomicUnordered(1),
        LoadFlavor::AtomicAcquire(4),
        LoadFlavor::AtomicSeqCst(128),
        LoadFlavor::Invariant,
    ] {
        all.push(LlInst::Load {
            dst: r(1),
            ty: "i64",
            ptr: r(2),
            flavor,
        });
    }
    for (volatile, align) in [(false, None), (true, None), (false, Some(16))] {
        all.push(LlInst::Store {
            ty: "i64",
            val: r(1),
            ptr: "@g".into(),
            volatile,
            align,
        });
    }
    for inbounds in [false, true] {
        all.push(LlInst::Gep {
            dst: r(1),
            inbounds,
            ty: "i8",
            ptr: r(2),
            idxs: args(2),
        });
    }
    for on in [false, true] {
        let frame = on.then(|| std::sync::Arc::<str>::from("m__\u{fc}ber"));
        for n in 0..3 {
            all.push(LlInst::Call {
                dst: on.then(|| r(9)),
                ret: "double",
                callee: "callee".into(),
                args: args(n),
                cconv: on.then_some("preserve_nonecc"),
                gc_leaf: on,
                no_inline: on,
                cold: on,
                frame: frame.clone(),
            });
            all.push(LlInst::CallIndirect {
                dst: r(9),
                ret: "double",
                fptr: r(8),
                args: args(n),
                gc_leaf: on,
                cold: on,
                frame: frame.clone(),
            });
        }
    }
    // Loop-ID nodes at every digit count: 0 renders no attachment.
    let mut metas = vec![None];
    for id in [0, 1, 9, 10, 99, 100, 12_345, u32::MAX] {
        for cold_arm in [None, Some(false), Some(true)] {
            metas.push(Some(Box::new(BranchMeta {
                loop_tag: Some(LoopTag {
                    region: None,
                    byte_view_fallback: true,
                    id,
                }),
                byte_view_version: id % 2 == 0,
                cold_arm,
            })));
        }
    }
    for meta in metas {
        all.push(LlInst::Br {
            label: "loop.7".into(),
            meta: meta.clone(),
        });
        all.push(LlInst::CondBr {
            cond: r(1),
            t: "a".into(),
            f: "b".into(),
            meta,
        });
    }
    all
}

#[test]
fn the_counted_length_is_the_rendered_length() {
    for inst in every_shape() {
        let mut text = String::new();
        inst.render_into(&mut text);
        assert_eq!(inst.text_len(), text.len(), "{text}");
    }
}

#[test]
fn attachments_render_as_llvm_reads_them() {
    let mut text = String::new();
    LlInst::CondBr {
        cond: r(1),
        t: "a".into(),
        f: "b".into(),
        meta: Some(Box::new(BranchMeta {
            loop_tag: Some(LoopTag {
                region: None,
                byte_view_fallback: false,
                id: 12,
            }),
            byte_view_version: true,
            cold_arm: Some(true),
        })),
    }
    .render_into(&mut text);
    assert_eq!(
        text,
        "  br i1 %r1, label %a, label %b, !llvm.loop !12, !perry.byte_view.version !{}, \
         !prof !{!\"branch_weights\", i32 1, i32 2000}"
    );
    assert_eq!(
        cold_arm_prof(false),
        "!prof !{!\"branch_weights\", i32 2000, i32 1}"
    );
}
