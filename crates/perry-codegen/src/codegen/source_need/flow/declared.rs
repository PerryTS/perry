//! What the modules declare, which every body may name.

use super::*;

impl<'a> Build<'a> {
    /// The graph before any body is read: names, signatures and entities of
    /// the declarations of every module.
    pub(super) fn declared(
        modules: &'a [(String, &'a Module)],
        links: &'a BTreeMap<(String, String), String>,
    ) -> Self {
        let paths: FxHashMap<&str, usize> = modules
            .iter()
            .enumerate()
            .map(|(i, (p, _))| (p.as_str(), i))
            .collect();
        let mut module_links: Vec<FxHashMap<&str, usize>> =
            vec![FxHashMap::default(); modules.len()];
        for ((importer, source), target) in links {
            if let (Some(&mi), Some(&ti)) =
                (paths.get(importer.as_str()), paths.get(target.as_str()))
            {
                module_links[mi].insert(source.as_str(), ti);
            }
        }
        let mut b = Build {
            modules,
            links: module_links,
            paths,
            keys: FxHashMap::default(),
            edges: Vec::new(),
            sinks: Vec::new(),
            sink_ids: vec![FxHashMap::default(); REASONS.len()],
            export_names: Vec::new(),
            export_ids: vec![FxHashMap::default(); modules.len()],
            module_exports: vec![Vec::new(); modules.len()],
            entities: Vec::new(),
            ent_index: FxHashMap::default(),
            valued: FxHashSet::default(),
            sigs: FxHashMap::default(),
            static_sigs: FxHashMap::default(),
            fn_names: vec![FxHashMap::default(); modules.len()],
            export_fns: RefCell::new(vec![FxHashMap::default(); modules.len()]),
            class_names: vec![FxHashMap::default(); modules.len()],
            global_names: vec![FxHashMap::default(); modules.len()],
            global_ids: vec![FxHashSet::default(); modules.len()],
            init_locals: vec![FxHashMap::default(); modules.len()],
            namespaces_materialized: BTreeSet::new(),
            user_call_props: modules.iter().any(|(_, m)| defines_call_props(m)),
            has_instance_hook: modules.iter().any(|(_, m)| module_has_instance_hook(m)),
            edge_count: 0,
            notes: BTreeMap::new(),
            samples: Vec::new(),
            unresolved_export_modules: BTreeSet::new(),
            relabel: FxHashMap::default(),
        };
        // Pre-pass: names, signatures and entities of declarations.
        for (mi, (_, m)) in modules.iter().enumerate() {
            for f in &m.functions {
                b.fn_names[mi].insert(f.name.as_str(), f.id);
                b.sigs.insert((mi, f.id), Build::sig_of(&f.params));
                b.entity(Ent::Func(mi, f.id), f.name.clone(), "function");
            }
            for c in &m.classes {
                b.class_names[mi].insert(c.name.as_str(), c.id);
                for a in &c.aliases {
                    b.class_names[mi].insert(a.as_str(), c.id);
                }
                b.entity(Ent::Class(mi, c.id), format!("class {}", c.name), "class");
                for f in &c.static_methods {
                    b.sigs.insert((mi, f.id), Build::sig_of(&f.params));
                    b.static_sigs
                        .insert((mi, c.name.clone(), f.name.clone()), f.id);
                }
            }
            for g in &m.globals {
                b.global_names[mi].insert(g.name.as_str(), g.id);
                b.global_ids[mi].insert(g.id);
            }
            for s in &m.init {
                if let Stmt::Let { id, name, .. } = s {
                    b.init_locals[mi].insert(name.as_str(), *id);
                }
            }
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lower(source: &str, name: &str) -> Module {
        let ast = perry_parser::parse_typescript(source, name).unwrap();
        perry_hir::lower_module(&ast, name, name).unwrap()
    }

    /// What an importer is told, asked twice, is what the search finds: for
    /// every name in every module, whichever is asked first.
    fn the_memo_answers_as_the_search(sources: &[(String, String)], names: &[&str]) -> usize {
        let lowered: Vec<_> = sources.iter().map(|(n, s)| lower(s, n)).collect();
        let named = sources.iter().map(|(name, _)| name.clone());
        let modules: Vec<_> = named.zip(&lowered).collect();
        let links: BTreeMap<_, _> = sources
            .iter()
            .flat_map(|(from, _)| sources.iter().map(move |(to, _)| (from, to)))
            .map(|(from, to)| ((from.clone(), format!("./{to}")), to.clone()))
            .collect();
        let mut questions: Vec<_> = (0..modules.len())
            .flat_map(|mi| names.iter().map(move |name| (mi, *name)))
            .collect();
        let mut found = 0;
        for _ in 0..2 {
            let build = Build::declared(&modules, &links);
            for _ in 0..2 {
                for &(mi, name) in &questions {
                    let told = build.export_function(mi, name, IMPORTER);
                    let searched = build.find_export_function(mi, name, IMPORTER);
                    assert_eq!(told, searched, "{name} of {}", modules[mi].0);
                    found += usize::from(told.is_some());
                }
            }
            questions.reverse();
        }
        found / 4
    }

    #[test]
    fn a_remembered_export_is_the_one_the_barrels_lead_to() {
        let program = [
            ("a", "export function one() {} export function both() {}"),
            (
                "b",
                "export function two() {} export function both() {} export default function three() {}",
            ),
            (
                "inner",
                "export * from './a'; export * from './b'; export { one as renamed } from './a';",
            ),
            // A cycle: `outer` and `round` export each other.
            ("outer", "export * from './inner'; export * from './round';"),
            (
                "round",
                "export * from './outer'; export function turn() {}",
            ),
            (
                "bridge",
                "import { both as kept } from './outer'; export { kept, kept as again }; export { default } from './b';",
            ),
        ];
        let sources = program.map(|(name, text)| (name.to_owned(), text.to_owned()));
        let names = [
            "one", "two", "both", "renamed", "turn", "kept", "again", "default", "absent",
        ];
        let found = the_memo_answers_as_the_search(&sources, &names);
        assert!(found >= 20, "{found} names found");
    }

    /// The limit on the depth is part of the answer: the first module of the
    /// chain is told nothing, a later one is told the function.
    #[test]
    fn a_remembered_export_keeps_the_limit_on_the_depth() {
        let mut sources: Vec<_> = (0..40)
            .map(|at| (format!("m{at}"), format!("export * from './m{}';", at + 1)))
            .collect();
        sources.push(("m40".into(), "export function far() {}".into()));
        let found = the_memo_answers_as_the_search(&sources, &["far"]);
        assert!(found > 20 && found < 41, "{found} modules reach it");
    }
}
