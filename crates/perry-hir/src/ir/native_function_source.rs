//! Exact lexical origins, independent of retained source text.
use super::FunctionSourceLocation;
use crate::types::FuncId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeFunctionTransform {
    Async,
    Generator,
    SplitRegion,
    Monomorph,
    CrossModule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFunctionDerivation {
    pub transform: NativeFunctionTransform,
    pub parent_module: String,
    pub parent: FuncId,
    pub child_module: String,
    pub child: FuncId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFunctionSource {
    pub module: String,
    pub location: FunctionSourceLocation,
    /// Arrow=1, async=2, generator=4, method/accessor=8, generated continuation=16.
    /// A strict ordinary function still has kind zero and remains constructible.
    pub kind: u32,
    pub derivations: Vec<NativeFunctionDerivation>,
}
impl NativeFunctionSource {
    pub fn derived(
        &self,
        parent_module: &str,
        parent: FuncId,
        child_module: &str,
        child: FuncId,
        transform: NativeFunctionTransform,
    ) -> Self {
        assert!(
            parent != child || parent_module != child_module,
            "self provenance derivation"
        );
        let mut source = self.clone();
        if matches!(
            transform,
            NativeFunctionTransform::Async
                | NativeFunctionTransform::Generator
                | NativeFunctionTransform::SplitRegion
        ) {
            source.kind |= 16;
        }
        source.derivations.push(NativeFunctionDerivation {
            transform,
            parent_module: parent_module.into(),
            parent,
            child_module: child_module.into(),
            child,
        });
        source
    }
}

#[cfg(all(test, feature = "native-frontend-host"))]
mod tests {
    use super::*;
    use crate::Module;
    fn lower(source: &str, install: bool) -> Module {
        crate::clear_current_module_source();
        if install {
            crate::set_current_module_source(source.into());
        }
        let ast = perry_parser::parse_typescript(source, "origin.mjs").unwrap();
        let module = crate::lower_module(&ast, "lexical/origin.mjs", "origin.mjs").unwrap();
        crate::clear_current_module_source();
        module
    }
    #[test]
    fn native_origins_capture_actual_ast_coordinates_and_kinds() {
        let source = "// \u{1f680}\r\nexport function top(){ function nested(){return 1;} return ()=>nested(); }\nclass C { constructor(){} method(){} static run(){} get value(){return 1;} set value(v){} }\nconst obj={m(){},async a(){},*g(){yield 1;},get x(){return 2;},set x(v){}};";
        let module = lower(source, true);
        assert!(
            module.native_function_sources.len() == 13,
            "{:?}",
            module.native_function_sources
        );
        for (&id, origin) in &module.native_function_sources {
            assert_eq!(origin.module, "lexical/origin.mjs");
            assert_eq!(
                origin.location,
                FunctionSourceLocation::from_source(
                    source,
                    origin.location.start,
                    origin.location.end
                )
                .unwrap()
            );
            assert_eq!(origin.kind, module.native_function_kinds[&id]);
            assert!(origin.derivations.is_empty());
        }
        let top = module.functions.iter().find(|f| f.name == "top").unwrap();
        assert_eq!(module.native_function_sources[&top.id].location.line, 2);
        assert_eq!(module.native_function_sources[&top.id].kind, 0);
        assert!(
            module
                .native_function_sources
                .values()
                .any(|s| s.kind & 1 != 0)
        );
        assert!(
            module
                .native_function_sources
                .values()
                .any(|s| s.kind == 10)
        );
        assert!(
            module
                .native_function_sources
                .values()
                .any(|s| s.kind == 12)
        );
    }
    #[test]
    fn native_origins_absent_source_keeps_ast_kind_without_fabricated_location() {
        let module = lower(
            "function ordinary(){} const a=()=>1; const o={m(){},get x(){return 1;}};",
            false,
        );
        assert!(module.native_function_sources.is_empty());
        assert!(module.native_function_kinds.values().any(|&kind| kind == 0));
        assert!(module.native_function_kinds.values().any(|&kind| kind == 1));
        assert!(module.native_function_kinds.values().any(|&kind| kind == 8));
    }
    #[test]
    fn native_origins_hash_exact_lexical_identity_kind_and_lineage_deterministically() {
        let mut module = lower("function f(){return 1;} const a=()=>2;", true);
        let hash = crate::stable_hash::hash_module(&module);
        let sources = module.native_function_sources.clone();
        module.native_function_sources.clear();
        let mut entries: Vec<_> = sources.into_iter().collect();
        entries.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
        module.native_function_sources.extend(entries);
        assert_eq!(hash, crate::stable_hash::hash_module(&module));
        let (&id, source) = module.native_function_sources.iter().next().unwrap();
        let original = source.clone();
        module.native_function_sources.get_mut(&id).unwrap().module = "other-module".into();
        assert_ne!(hash, crate::stable_hash::hash_module(&module));
        module.native_function_sources.insert(
            id,
            original.derived(
                "lexical/origin.mjs",
                id,
                "destination",
                999,
                NativeFunctionTransform::CrossModule,
            ),
        );
        assert_ne!(hash, crate::stable_hash::hash_module(&module));
    }
    #[test]
    fn native_origins_monomorphization_preserves_exact_parent_definition() {
        let mut module = lower(
            "function identity<T>(x:T):T{return x;} const result=identity<number>(3);",
            true,
        );
        let original = module
            .functions
            .iter()
            .find(|f| f.name == "identity")
            .unwrap()
            .id;
        let source = module.native_function_sources[&original].clone();
        crate::monomorphize_module(&mut module);
        let specialized = module
            .functions
            .iter()
            .find(|f| f.id != original && f.name.starts_with("identity$"))
            .unwrap();
        let derived = &module.native_function_sources[&specialized.id];
        assert_eq!(derived.location, source.location);
        assert_eq!(derived.module, source.module);
        assert_eq!(
            derived.derivations.last().unwrap().transform,
            NativeFunctionTransform::Monomorph
        );
        assert_eq!(derived.derivations.last().unwrap().parent, original);
        assert_eq!(derived.kind, 0);
    }
}
