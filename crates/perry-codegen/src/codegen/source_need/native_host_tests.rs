use super::{Class3, Ent, class_id, fid, run_links, strict};
use perry_hir::BrowserCodeType;

#[test]
fn native_browser_keeps_source_observed_through_the_realm() {
    let source = r#"
        function template() {} function converted() {} function added() {} function method() {}
        function receiver() {} function key() {}
        function K() {} function make() { class K { /*class source*/ } return K; }
        const obj = {}; obj[key] = 1;
        const first = make(), second = make();
        console.log(`${template}`, String(converted), '' + added, method.toString(),
                    Function.prototype.toString.call(receiver), Object.keys(obj)[0],
                    String(first), first === second, K());
    "#;
    for goal in [BrowserCodeType::Module, BrowserCodeType::Script] {
        let path = "entry.js";
        let parsed = perry_parser::parse_typescript(source, path).unwrap();
        perry_hir::set_current_module_source(source.to_owned());
        let lowered = perry_hir::lower_module_full(
            &parsed,
            path,
            path,
            1,
            perry_hir::LowerOptions {
                is_entry_module: true,
                browser_code_type: Some(goal),
                ..perry_hir::LowerOptions::default()
            },
        );
        perry_hir::clear_current_module_source();
        let module = lowered.unwrap().0;
        let need = run_links(&[(path, &module)], &[]);
        for name in [
            "template",
            "converted",
            "added",
            "method",
            "receiver",
            "key",
        ] {
            let id = fid(&module, name);
            assert_eq!(
                strict(&need, Ent::Func(0, id)),
                Class3::MayStringify,
                "{goal:?} {name}"
            );
            assert_eq!(
                module.closure_source_text[&id].text.as_str(),
                format!("function {name}() {{}}")
            );
        }
        let id = class_id(&module, "K");
        assert_eq!(
            strict(&need, Ent::Class(0, id)),
            Class3::MayStringify,
            "{goal:?}"
        );
        assert_eq!(
            module.class_source_text[&id].as_str(),
            "class K { /*class source*/ }"
        );
    }
}
