//! The classes that the names of `ClassFamilySyntax::run_once_classes` mean.

use std::collections::{BTreeMap, BTreeSet};

use perry_hir::{Class, Module};

/// The registered name and the id of each class that `names` means.
///
/// A name in `names` is written by exactly one class of the source. The class
/// can be registered under another name, and an unnamed class expression can be
/// registered under this one, taken from its binding. So the class is the one
/// whose own source begins with the name; a name with no such class, or with
/// several, means none.
pub(super) fn classes<'m>(module: &'m Module, names: &BTreeSet<String>) -> BTreeMap<&'m str, u32> {
    let mut found: BTreeMap<&str, Vec<&Class>> = BTreeMap::new();
    for class in &module.classes {
        if class.is_imported_stub() || class.specialized_from.is_some() {
            continue;
        }
        let written = module.class_source_text.get(&class.id);
        if let Some(name) = written.and_then(|text| names.get(written_name(text)?)) {
            found.entry(name).or_default().push(class);
        }
    }
    found
        .into_values()
        .filter_map(|classes| match classes.as_slice() {
            [class] => Some((class.name.as_str(), class.id)),
            _ => None,
        })
        .collect()
}

/// `Name` of a source that begins with `class Name`.
fn written_name(source: &str) -> Option<&str> {
    let rest = source.strip_prefix("class")?;
    let name = rest.trim_start();
    if name.len() == rest.len() {
        return None;
    }
    let end = name.find(|c: char| c.is_whitespace() || c == '{' || c == '<')?;
    Some(&name[..end]).filter(|name| !matches!(*name, "" | "extends" | "implements"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str =
        "(function () { class Leaf extends Base { first() { return 1; } } hold(Leaf); })();";

    fn module(source: &str) -> (perry_hir::Module, BTreeSet<String>) {
        let ast = perry_parser::parse_typescript(source, "/leaf.ts").unwrap();
        // The text of a class is cut from the source that is set here.
        perry_hir::set_current_module_source(source.to_string());
        let module = perry_hir::lower_module(&ast, "/leaf.ts", "/leaf.ts").unwrap();
        perry_hir::clear_current_module_source();
        (module, perry_hir::lower::run_once_class_names(&ast))
    }

    /// The method that each run-once class of `source` declares.
    fn once(source: &str) -> Vec<String> {
        let (module, names) = module(&format!("import {{ Base, hold }} from './base'; {source}"));
        let ids = classes(&module, &names);
        module
            .classes
            .iter()
            .filter(|c| ids.get(c.name.as_str()) == Some(&c.id))
            .map(|c| c.methods[0].name.clone())
            .collect()
    }

    #[test]
    fn only_the_class_that_runs_once_is_found() {
        assert_eq!(once(FIRST), ["first"]);
        let body = "extends Base { later() { return 2; } }";
        for later in [
            format!("function make() {{ const Leaf = class {body}; return Leaf; }}"),
            format!("function make() {{ let Leaf; Leaf = class {body}; return Leaf; }}"),
            format!("function make(Leaf = class {body}) {{ return Leaf; }}"),
            format!("function make() {{ return {{ Leaf: class {body} }}.Leaf; }}"),
            format!("const make = () => {{ const Leaf = class {body}; return Leaf; }};"),
        ] {
            let calls = "make(); make();";
            assert_eq!(
                once(&format!("{FIRST} {later} {calls}")),
                ["first"],
                "{later}"
            );
            assert_eq!(
                once(&format!("{later} {FIRST} {calls}")),
                ["first"],
                "{later}"
            );
        }
    }

    #[test]
    fn a_name_that_two_classes_write_means_none() {
        for later in ["class Leaf extends Base", "return class Leaf extends Base"] {
            let later = format!("function make() {{ {later} {{ later() {{}} }} }}");
            assert!(once(&format!("{FIRST} {later} make(); make();")).is_empty());
        }
    }

    #[test]
    fn two_classes_with_the_same_text_mean_none() {
        // The scan never names such a class; the search refuses it as well.
        let text = "{ class Leaf extends Base { same() {} } hold(Leaf); }";
        let (module, names) = module(&format!("{text} {text}"));
        assert!(names.is_empty());
        assert_eq!(module.classes.len(), 2);
        assert!(classes(&module, &["Leaf".to_string()].into()).is_empty());
    }

    #[test]
    fn the_whole_name_counts() {
        let longer = "class LeafX extends Base { longer() {} } hold(LeafX);";
        assert_eq!(once(&format!("{FIRST} {longer}")), ["first", "longer"]);
        assert_eq!(once(&format!("{longer} {FIRST}")).len(), 2);
        let (module, _) = module(longer);
        assert!(classes(&module, &["Leaf".to_string()].into()).is_empty());
    }

    #[test]
    fn the_forms_of_a_declaration() {
        let body = "extends Base { first() {} }";
        assert_eq!(once(&format!("class\n  Leaf {body}")), ["first"]);
        assert_eq!(once(&format!("export class Leaf {body}")), ["first"]);
        // The scan does not name a default export.
        assert!(once(&format!("export default class Leaf {body}")).is_empty());
        // A comment before the name hides it; no class is taken for it.
        assert!(once(&format!("class /* a */ Leaf {body}")).is_empty());
        let later =
            "function make() { const Leaf = class extends Base { later() {} }; return Leaf; }";
        assert!(once(&format!("class /* a */ Leaf {body} {later}")).is_empty());
        // Layouts refuse a decorated class, found here or not.
        let decorated = once(&format!("@hold class Leaf {body} {later}"));
        assert!(!decorated.contains(&"later".to_string()));
    }

    #[test]
    fn a_class_is_found_when_its_name_is_used_outside_of_its_scope() {
        assert_eq!(once(&format!("{FIRST} hold(typeof Leaf);")), ["first"]);
    }

    #[test]
    fn the_name_is_read_from_the_source_of_the_class() {
        assert_eq!(written_name("class A {}"), Some("A"));
        assert_eq!(written_name("class A{}"), Some("A"));
        assert_eq!(written_name("class A<T> extends B<T> {}"), Some("A"));
        assert_eq!(written_name("class\n  A extends B {}"), Some("A"));
        assert_eq!(written_name("class {}"), None);
        assert_eq!(written_name("class{}"), None);
        assert_eq!(written_name("class extends B {}"), None);
        assert_eq!(written_name("@d class A {}"), None);
    }
}
