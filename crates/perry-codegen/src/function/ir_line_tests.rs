use super::*;

fn parse(ir: &str) -> Body {
    Body::parse(ir.to_string())
}

fn only(body: &Body) -> Line {
    assert_eq!(body.lines().len(), 1);
    body.lines()[0]
}

fn site(ir: &str) -> (Option<String>, Site) {
    let body = parse(ir);
    let Op::Call(site) = only(&body).op else {
        panic!("`{ir}` is a call: {:?}", only(&body).op);
    };
    (
        site.callee.map(|callee| body.name(callee).to_string()),
        site,
    )
}

#[test]
fn parsing_changes_no_byte() {
    let ir = "define void @f(i64 %a) {\nentry:\n\n  %b = add i64 %a, 1\n  ret void\n}\n";
    assert_eq!(parse(ir).into_text(), ir);
    // As `str::lines` reads it: a missing last newline is added.
    assert_eq!(parse("  ret void").into_text(), "  ret void\n");
    assert_eq!(parse("").into_text(), "");
}

#[test]
fn a_word_access_names_its_type_and_pointer() {
    let body = parse("  %r1 = load double, ptr %slot\n");
    let line = only(&body);
    assert_eq!(line.result, body.find("%r1"));
    assert_eq!(
        line.op,
        Op::Load {
            ty: Ty::Double,
            ptr: body.find("%slot").unwrap()
        }
    );
    // Anything behind the pointer, or another type, is no word access.
    for other in [
        "  %r1 = load double, ptr %slot, align 8\n",
        "  %r1 = load i32, ptr %slot\n",
        "  %r1 = load volatile i64, ptr %slot\n",
    ] {
        assert_eq!(only(&parse(other)).op, Op::Other, "{other}");
    }

    let body = parse("  store i64 ptrtoint (ptr @g to i64), ptr %slot\n");
    let Op::Store {
        ty,
        value,
        local,
        ptr,
    } = only(&body).op
    else {
        panic!("a store");
    };
    assert_eq!((ty, local), (Ty::I64, None));
    assert_eq!(body.str(value), "ptrtoint (ptr @g to i64)");
    assert_eq!(body.name(ptr), "slot");
    let body = parse("  store ptr addrspace(1) %v, ptr @g\n");
    let Op::Store { ty, local, ptr, .. } = only(&body).op else {
        panic!("a store");
    };
    assert_eq!((ty, local), (Ty::Root, body.find("%v")));
    assert_eq!(body.global(ptr), Some("g"));
}

#[test]
fn a_call_names_its_callee_and_its_attribute_position() {
    let (callee, call) = site("  %a = tail call i64 @f(i64 %x, ptr @g) cold\n");
    assert_eq!(callee.as_deref(), Some("@f"));
    assert!(call.bare && call.plain_type && !call.leaf && !call.invoke && !call.asm);
    assert_eq!(call.args_end, Some(call.end));

    // A return type with a parenthesis is not the argument list.
    let (callee, call) = site("  %a = call ptr addrspace(1) @f(ptr addrspace(1) %p)\n");
    assert_eq!(callee.as_deref(), Some("@f"));
    assert!(call.bare && !call.plain_type);

    // A function an indirect call is handed is not its callee.
    let (callee, call) = site("  call void %f(ptr @g)\n");
    assert_eq!(callee, None);
    assert!(call.bare && !call.asm);

    let ir = "  %a = invoke i64 @f(i64 0) \"gc-leaf-function\" to label %ok unwind label %pad\n";
    let (_, call) = site(ir);
    assert!(call.invoke && call.leaf && !call.bare);
    assert!(ir[call.end as usize..].starts_with(" to label %ok"));
    assert!(ir[call.args_end.unwrap() as usize..].starts_with(" \"gc-leaf-function\""));

    let (callee, call) = site("  call void asm sideeffect \"\", \"~{memory}\"()\n");
    assert_eq!(callee, None);
    assert!(call.asm && call.bare && !call.leaf);

    assert_eq!(
        only(&parse("; call void @f() is documentation\n")).op,
        Op::Other
    );
}

#[test]
fn the_root_directives_name_slot_and_pointer() {
    let body = parse("  call void @js_shadow_slot_bind(i32 7, ptr %slot)\n");
    assert_eq!(
        only(&body).op,
        Op::ShadowBind {
            slot: 7,
            ptr: body.find("%slot").unwrap()
        }
    );
    let body = parse("  call void @js_shadow_slot_set(i32 7, i64 %v)\n");
    assert_eq!(only(&body).op, Op::ShadowSet);
}

#[test]
fn a_label_and_its_uses_are_one_name() {
    let body = parse("a:\n  br i1 %c, label %a, label %eh.cont1\neh.cont1:\n");
    let (a, cont) = (body.find("%a").unwrap(), body.find("%eh.cont1").unwrap());
    assert_eq!(
        body.lines()[0].op,
        Op::Label {
            name: a,
            bare: true
        }
    );
    // The condition is mentioned, but it is no target.
    assert_eq!(
        body.targets(&body.lines()[1]).collect::<Vec<_>>(),
        [a, cont]
    );
}

/// Names that share a prefix stay apart, and stay themselves when the index
/// grows past its first size.
#[test]
fn every_name_keeps_its_id() {
    let ir: String = (0..5_000)
        .map(|i| format!("  %r{i} = add i64 %r{i}.x, {i}\n"))
        .collect();
    let body = parse(&ir);
    assert_eq!(body.name_count(), 10_000);
    for (i, line) in body.lines().iter().enumerate() {
        assert_eq!(body.name(line.result.unwrap()), format!("r{i}"));
        let Op::Add { lhs, rhs } = line.op else {
            panic!("an add");
        };
        assert_eq!(body.name(lhs), format!("r{i}.x"));
        assert_eq!(rhs, i as i64);
    }
}

/// A pushed line gets the form the parser gives the same text in a body.
#[test]
fn a_pushed_line_is_parsed_like_any_other() {
    let mut body = parse("  %a = call i64 @f(i64 %x) cold\n  ret i64 %a\n");
    body.rewrite(|out, i, line| match line.op {
        Op::Call(site) if i == 0 => out.push_leaf_marked(line, site.end),
        _ => {
            out.keep(line);
            out.push("  %b = load i64, ptr %x\n  store i64 %b, ptr %a\n");
        }
    });
    let text = "  %a = call i64 @f(i64 %x) cold \"gc-leaf-function\"\n  ret i64 %a\n  %b = load i64, ptr %x\n  store i64 %b, ptr %a\n";
    let forms = |body: &Body| -> Vec<String> {
        body.lines()
            .iter()
            .map(|line| {
                let names: Vec<_> = body
                    .mentions(line)
                    .iter()
                    .map(|m| body.name(m.name))
                    .collect();
                let result = line.result.map(|result| body.name(result));
                let kind = match line.op {
                    Op::Call(site) => format!("call {} {}", site.leaf, site.end),
                    Op::Load { ty, ptr } => format!("load {ty:?} {}", body.name(ptr)),
                    Op::Store { ty, ptr, .. } => format!("store {ty:?} {}", body.name(ptr)),
                    op => format!("{op:?}"),
                };
                format!("{result:?} {kind} {names:?}")
            })
            .collect()
    };
    assert_eq!(forms(&body), forms(&parse(text)));
    assert_eq!(body.into_text(), text);
}
