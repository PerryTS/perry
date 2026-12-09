use super::*;
use perry_hir::{Expr, Stmt};

#[test]
fn the_hot_wrapper_reads_the_outer_class_binding() {
    let src = include_str!("class_lexical_binding.ts");
    let ast = perry_parser::parse_typescript(src, "binding.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "binding", "binding.ts").unwrap();
    let lowered = format!("{hir:?}");
    assert!(
        lowered.contains("js_class_lexical_binding_get"),
        "missing getter"
    );
    assert!(
        lowered.contains("js_class_lexical_binding_set"),
        "missing setter"
    );
    let base = hir.classes.iter().find(|c| c.name == "BaseClass1").unwrap();
    let inner = base
        .static_methods
        .iter()
        .find(|m| m.name == "self")
        .unwrap();
    assert!(inner.body.iter().any(|stmt| matches!(stmt,
        Stmt::Return(Some(Expr::ClassRef(name)), _) if name == "BaseClass1"
    )));
    crate::topstop::capture_on();
    let pf = compute(&[("binding.ts".into(), &hir)], &FactsConfig::default());
    let stops = crate::topstop::take_captured();
    assert!(stops.is_empty(), "{}", stops.join("\n"));
    assert!(pf.body_reach.complete);
    for class in ["BaseClass1", "Replacement"] {
        let c = hir.classes.iter().find(|c| c.name == class).unwrap();
        let runs = |name| {
            let method = c.static_methods.iter().find(|m| m.name == name).unwrap();
            pf.body_reach
                .bodies
                .iter()
                .any(|(_, id, _)| *id == method.id)
        };
        assert!(runs("probe"), "wrapper result must reach {class}.probe");
        assert_eq!(
            runs("assignedProbe"),
            class == "Replacement",
            "setter result for {class}"
        );
        assert_eq!(
            runs("innerProbe"),
            class == "BaseClass1",
            "inner name of {class}"
        );
    }
}

#[test]
fn an_unwritten_binding_returns_its_own_constructor() {
    let source = r#"
        const read = () => Original;
        const writeOriginal = () => { Original = Replacement; };
        const writeOther = () => { Other = Replacement; };
        class Original { static probe() {} }
        class Other {}
        class Replacement { static probe() {} }
        writeOther();
        read().probe();
    "#;
    let ast = perry_parser::parse_typescript(source, "separate.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "separate", "separate.ts").unwrap();
    assert!(format!("{hir:?}").contains("js_class_lexical_binding_get"));
    crate::topstop::capture_on();
    let pf = compute(&[("separate.ts".into(), &hir)], &FactsConfig::default());
    let stops = crate::topstop::take_captured();
    assert!(stops.is_empty(), "{}", stops.join("\n"));
    assert!(pf.body_reach.complete);
    for name in ["Original", "Replacement"] {
        let c = hir.classes.iter().find(|c| c.name == name).unwrap();
        let probe = c.static_methods.iter().find(|m| m.name == "probe").unwrap();
        assert_eq!(
            pf.body_reach
                .bodies
                .iter()
                .any(|(_, id, _)| *id == probe.id),
            name == "Original",
            "read of Original reaches {name}.probe"
        );
    }
}
