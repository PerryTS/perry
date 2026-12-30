//! Constructor contracts and the program's layout families, shared by every
//! module's codegen.

use std::sync::Arc;

use super::super::pass_results::{FactsOf, KeptPasses};
use super::*;
use perry_codegen::layout_families::{Births, Heritage, KeyUse, ModuleCensus, Receivers};
use std::cell::RefCell;

/// What a session keeps of the census of each module. The families and the
/// colours, which rest on several modules, are decided in every build.
#[derive(Default)]
pub(crate) struct KeptCensus {
    key_use: FactsOf<Arc<KeyUse>>,
    receivers: FactsOf<Arc<Receivers>>,
    births: FactsOf<Arc<Births>>,
    heritage: FactsOf<Arc<Heritage>>,
}

/// The census of a module: what the build before found where the module has
/// not changed since.
struct Census<'a> {
    ctx: &'a CompilationContext,
    kept: Option<&'a KeptCensus>,
    /// The first kept result `PERRY_DEV_VERIFY` found to be another.
    failed: RefCell<Option<anyhow::Error>>,
}

impl<'a> Census<'a> {
    fn of(ctx: &'a CompilationContext) -> Self {
        let kept: Option<&KeptPasses> = ctx.pass_results.as_deref();
        Self {
            ctx,
            kept: kept.map(|kept| &kept.census),
            failed: RefCell::default(),
        }
    }

    fn part<Part: PartialEq + std::fmt::Debug>(
        &self,
        table: impl FnOnce(&KeptCensus) -> &FactsOf<Arc<Part>>,
        path: &str,
        find: impl Fn() -> Part,
    ) -> Arc<Part> {
        let path = Path::new(path);
        let identity = self.ctx.final_identities.get(path);
        let kept = self.kept.map(table);
        FactsOf::of(kept, path, identity, || Arc::new(find())).unwrap_or_else(|error| {
            self.failed.borrow_mut().get_or_insert(error);
            Arc::new(find())
        })
    }

    fn finish(self) -> Result<()> {
        if let Some(error) = self.failed.into_inner() {
            return Err(error);
        }
        if let Some(kept) = self.kept {
            let in_program = |path: &Path| self.ctx.native_modules.contains_key(path);
            kept.key_use.finish("key use", in_program);
            kept.receivers.finish("receiver groups", in_program);
            kept.births.finish("class births", in_program);
            kept.heritage.finish("class heritage", in_program);
        }
        Ok(())
    }
}

impl ModuleCensus for Census<'_> {
    fn key_use(&self, path: &str, hir: &perry_hir::Module) -> Arc<KeyUse> {
        self.part(|kept| &kept.key_use, path, || KeyUse::of(hir))
    }
    fn receivers(&self, path: &str, hir: &perry_hir::Module) -> Arc<Receivers> {
        self.part(|kept| &kept.receivers, path, || Receivers::of(hir))
    }
    fn births(&self, path: &str, hir: &perry_hir::Module) -> Arc<Births> {
        self.part(|kept| &kept.births, path, || Births::of(hir))
    }
    fn heritage(&self, path: &str, hir: &perry_hir::Module) -> Arc<Heritage> {
        self.part(|kept| &kept.heritage, path, || Heritage::of(hir))
    }
}

/// Constructor contracts and layout families every module shares.
pub(super) struct Layouts {
    pub(super) constructor_contracts: perry_codegen::ResolvedConstructorContracts,
    pub(super) program_layouts: std::sync::Arc<perry_codegen::ProgramLayouts>,
}

pub(super) fn compute(
    args: &CompileArgs,
    ctx: &CompilationContext,
    options: &module_options::PreparedOptions,
    facts: Option<&perry_wpfacts::ProgramFacts>,
) -> Result<Layouts> {
    // Classless modules and context-free constructors ask for no imports.
    let mut constructor_contracts = perry_codegen::ConstructorContracts::default();
    for (path, module) in &ctx.native_modules {
        if module.classes.is_empty() {
            continue;
        }
        let prefix = compute_module_prefix(
            &path.to_string_lossy(),
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        );
        if module
            .classes
            .iter()
            .all(|class| perry_codegen::context_free_ctor_param_count(class).is_some())
        {
            constructor_contracts.record(&prefix, module, &[]);
        } else {
            let imported = options.imported_classes(path);
            let imported = imported.map_err(|error| anyhow!(error))?;
            constructor_contracts.record(&prefix, module, imported);
        }
    }
    let constructor_contracts = constructor_contracts.resolve(facts.map(|f| &f.super_unrelinked));
    // Object model case 2c: the program's static class families and global
    // key colouring, one value for every module (its digest keys the object
    // cache). `PERRY_LAYOUT_REPORT=1` prints the colouring's slot cost.
    // Re-exports have no HIR Import row. Use the driver's resolved graph,
    // including package/symlink identity, rather than reconstructing paths.
    let mut layout_reexports = std::collections::BTreeMap::new();
    for (path, module) in &ctx.native_modules {
        for export in &module.exports {
            let source = match export {
                perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::ExportAll { source }
                | perry_hir::Export::NamespaceReExport { source, .. } => source,
                _ => continue,
            };
            if let Some((resolved, _)) = resolve_import_with_context(source, path, ctx) {
                layout_reexports.insert(
                    (path.to_string_lossy().into_owned(), source.clone()),
                    resolved.to_string_lossy().into_owned(),
                );
            }
        }
    }
    // A `--native-dynamic-layouts` image shares the application image's
    // agent and owns none of its static layouts: it colours no keys (the
    // agent's one colouring is the application's).
    let facts_late = facts_late(facts);
    let census = Census::of(ctx);
    let program_layouts =
        std::sync::Arc::new(perry_codegen::layout_families::compute_image_with_facts(
            ctx.native_modules
                .iter()
                .map(|(path, m)| (path.to_str().expect("module path"), m)),
            args.output_type == "executable",
            !args.native_host.native_dynamic_layouts,
            &layout_reexports,
            &facts_late,
            &census,
        ));
    census.finish()?;
    Ok(Layouts {
        constructor_contracts,
        program_layouts,
    })
}

/// R-LATE-SLOTS / DEL-KEY: the literal classes whose layout the facts own
/// (`TemplateFacts::late_keys`, `deleted`). A class two templates describe
/// differently gets no entry (its family keeps the census's late keys).
fn facts_late(
    facts: Option<&perry_wpfacts::ProgramFacts>,
) -> std::collections::BTreeMap<u32, perry_codegen::layout_families::FactsLate> {
    use perry_codegen::layout_families::FactsLate;
    let mut out: std::collections::BTreeMap<u32, Option<FactsLate>> = Default::default();
    let Some(pf) = facts.filter(|pf| !pf.stats.aborted) else {
        return Default::default();
    };
    for t in &pf.templates {
        let Some(cid) = t
            .class_id
            .filter(|_| t.kind == "litclass" && t.prefix_stable)
        else {
            continue;
        };
        if t.late_keys.is_empty() && t.deleted.is_empty() {
            continue;
        }
        let f = FactsLate {
            birth: t.birth_keys.clone(),
            late: t.late_keys.clone(),
            deleted: !t.deleted.is_empty(),
        };
        out.entry(cid)
            .and_modify(|e| {
                if e.as_ref() != Some(&f) {
                    *e = None;
                }
            })
            .or_insert(Some(f));
    }
    out.into_iter().filter_map(|(c, f)| Some((c, f?))).collect()
}

#[cfg(test)]
mod tests {
    use super::super::super::pass_results::Identities;
    use super::*;

    const LEAF: &str = "/virtual/leaf.ts";

    /// A build of the one module `source` in the session `kept`.
    fn build(kept: &Arc<KeptPasses>, source: &str) -> CompilationContext {
        let ast = perry_parser::parse_typescript(source, LEAF).unwrap();
        let module = perry_hir::lower_module(&ast, "leaf", LEAF).unwrap();
        let mut ctx = CompilationContext::new(PathBuf::from("/virtual"));
        ctx.native_modules.insert(PathBuf::from(LEAF), module);
        ctx.final_identities = Identities::now(Some(kept), &ctx.native_modules);
        ctx.pass_results = Some(Arc::clone(kept));
        ctx
    }

    type Parts = (Arc<KeyUse>, Arc<Receivers>, Arc<Births>, Arc<Heritage>);

    fn parts(ctx: &CompilationContext) -> Parts {
        let census = Census::of(ctx);
        let hir = ctx.native_modules.get(Path::new(LEAF)).unwrap();
        let found = (
            census.key_use(LEAF, hir),
            census.receivers(LEAF, hir),
            census.births(LEAF, hir),
            census.heritage(LEAF, hir),
        );
        census.finish().unwrap();
        found
    }

    #[test]
    fn a_module_that_stayed_keeps_its_census_and_a_changed_one_does_not() {
        let kept = Arc::new(KeptPasses::default());
        let source = "class A { x = 1; } const a = new A(); console.log(a.x);";
        let first = parts(&build(&kept, source));
        let second = parts(&build(&kept, source));
        assert!(Arc::ptr_eq(&first.0, &second.0));
        assert!(Arc::ptr_eq(&first.1, &second.1));
        assert!(Arc::ptr_eq(&first.2, &second.2));
        assert!(Arc::ptr_eq(&first.3, &second.3));
        let edited = format!("{source} const o = {{ late: 1 }}; console.log(o.late);");
        let now = parts(&build(&kept, &edited));
        assert_ne!(now.0, second.0);
        let mut one_shot = build(&kept, &edited);
        one_shot.pass_results = None;
        assert_eq!(now, parts(&one_shot));
    }

    #[test]
    fn a_module_that_left_is_forgotten_and_a_failed_compare_is_returned() {
        let kept = Arc::new(KeptPasses::default());
        let mut ctx = build(&kept, "const a = 1;");
        parts(&ctx);
        assert!(kept.census.key_use.keeps(Path::new(LEAF)));
        let census = Census::of(&ctx);
        census.failed.replace(Some(anyhow!("another result")));
        let failed = census.finish().unwrap_err();
        assert_eq!(failed.to_string(), "another result");
        ctx.native_modules = Default::default();
        Census::of(&ctx).finish().unwrap();
        assert!(!kept.census.key_use.keeps(Path::new(LEAF)));
    }
}
