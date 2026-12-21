//! `declare function` on `--target web-runtime`: the page implements it.
use super::super::CompilationContext;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Points each module's calls to its own `declare function`s at a host import.
/// `js_*` / `perry_*` names, `perry.nativeLibrary` symbols and the names the
/// compiler implements itself still link, as on native.
/// Every name bound to the page gets one compile warning, unless `quiet`.
/// Returns whether any module has one.
pub(super) fn bind_declares(
    ctx: &CompilationContext,
    modules: &[PathBuf],
    options: &mut [Result<perry_codegen::CompileOptions, String>],
    quiet: bool,
) -> bool {
    // Each name the page must supply, with the first module declaring it.
    let mut unbound: BTreeMap<&str, &Path> = BTreeMap::new();
    for (path, options) in modules.iter().zip(options) {
        let (Some(module), Ok(options)) = (ctx.native_modules.get(path), options) else {
            continue;
        };
        for (name, ..) in &module.extern_funcs {
            let linked = name.starts_with("js_")
                || name.starts_with("perry_")
                || perry_hir::is_builtin_function(name)
                // The other names `lower_call/extern_func.rs` answers without a symbol.
                || matches!(
                    name.as_str(),
                    "getAppVersion" | "getAppBuildNumber" | "getBundleId"
                )
                || options
                    .native_library_functions
                    .iter()
                    .any(|(symbol, ..)| symbol == name);
            if !linked {
                options
                    .import_function_ffi_aliases
                    .insert(name.clone(), perry_codegen::web_ffi::alias(name));
                unbound.entry(name).or_insert(path);
            }
        }
    }
    if !quiet && !unbound.is_empty() {
        let cwd = std::env::current_dir().ok();
        let mut lines = BTreeMap::new();
        let mut declared: Vec<_> = unbound
            .iter()
            .map(|(name, path)| {
                let lines = lines.entry(*path).or_insert_with(|| {
                    std::fs::read_to_string(path)
                        .map(|text| declare_lines(&text, path))
                        .unwrap_or_default()
                });
                (*path, lines.get(*name).copied(), *name)
            })
            .collect();
        declared.sort();
        let declared: Vec<(&str, String)> = declared
            .into_iter()
            .map(|(path, line, name)| (name, location(path, line, cwd.as_deref())))
            .collect();
        eprint!("{}", warning(&declared));
    }
    !unbound.is_empty()
}

const DECLARED: &str = "declared with 'declare function' but";
const UNIMPLEMENTED: &str = "no implementation for --target web";
const AT_RUN_TIME: &str = "looked up in globalThis.__ffiImports at run time and throws a \
     TypeError if the page does not provide it";

/// The warning for `declared` (name, location) pairs: one line per name, or
/// one line naming the count and an indented list once there are more than three.
fn warning(declared: &[(&str, String)]) -> String {
    if declared.len() <= 3 {
        return declared
            .iter()
            .map(|(name, at)| {
                format!(
                    "warning: '{name}' is {DECLARED} has {UNIMPLEMENTED}; it is {AT_RUN_TIME} ({at})\n"
                )
            })
            .collect();
    }
    let mut text = format!(
        "warning: {} functions are {DECLARED} have {UNIMPLEMENTED}; each is {AT_RUN_TIME}:\n",
        declared.len()
    );
    for (name, at) in declared {
        text.push_str(&format!("  {name} ({at})\n"));
    }
    text
}

/// `file:line`, relative to `cwd` when the file is inside it.
fn location(path: &Path, line: Option<usize>, cwd: Option<&Path>) -> String {
    let shown = cwd
        .and_then(|cwd| path.strip_prefix(cwd.canonicalize().ok()?).ok())
        .unwrap_or(path);
    match line {
        Some(line) => format!("{}:{line}", shown.display()),
        None => shown.display().to_string(),
    }
}

/// The 1-based line of the first body-less `function` declaration of each name
/// in `text`, read from its parsed span, so a comment or string spelling the
/// same declaration does not count. Empty when `text` does not parse.
fn declare_lines(text: &str, path: &Path) -> BTreeMap<String, usize> {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Declares<'a> {
        text: &'a str,
        lines: BTreeMap<String, usize>,
    }
    impl Visit for Declares<'_> {
        fn visit_fn_decl(&mut self, decl: &swc_ecma_ast::FnDecl) {
            // SWC numbers a lone source file's bytes from 1.
            let offset = (decl.ident.span.lo.0 as usize).checked_sub(1);
            if let (None, Some(before)) = (
                &decl.function.body,
                offset.and_then(|offset| self.text.get(..offset)),
            ) {
                self.lines
                    .entry(decl.ident.sym.to_string())
                    .or_insert_with(|| before.matches('\n').count() + 1);
            }
            decl.visit_children_with(self);
        }
    }
    let mut declares = Declares {
        text,
        lines: BTreeMap::new(),
    };
    if let Ok(module) =
        perry_parser::parse_typescript_with_warnings(text, &path.to_string_lossy(), &mut Vec::new())
    {
        module.visit_with(&mut declares);
    }
    declares.lines
}

#[cfg(test)]
mod tests {
    use super::{declare_lines, warning};

    #[test]
    fn a_few_names_get_a_line_each() {
        let text = warning(&[("hostInc", "src/app.ts:3".into())]);
        assert_eq!(
            text,
            "warning: 'hostInc' is declared with 'declare function' but has no implementation for \
             --target web; it is looked up in globalThis.__ffiImports at run time and \
             throws a TypeError if the page does not provide it (src/app.ts:3)\n"
        );
    }

    #[test]
    fn more_than_three_names_are_one_list() {
        let declared: Vec<(&str, String)> = ["a", "b", "c", "d"]
            .iter()
            .map(|n| (*n, format!("x.ts:{n}")))
            .collect();
        let text = warning(&declared);
        assert!(
            text.starts_with("warning: 4 functions are declared"),
            "{text}"
        );
        assert_eq!(text.matches("warning:").count(), 1, "{text}");
        assert!(text.ends_with("  c (x.ts:c)\n  d (x.ts:d)\n"), "{text}");
    }

    #[test]
    fn the_declaration_line_is_the_declared_name() {
        let app = std::path::Path::new("app.ts");
        let text = "// declare function hostInc(n: number): number;\n\
                    const s = 'declare function hostInc';\nfunction hostIncr() {}\n\
                    export declare function  hostInc(n: number): number;\n";
        let lines = declare_lines(text, app);
        assert_eq!(
            lines.into_iter().collect::<Vec<_>>(),
            [("hostInc".into(), 4)]
        );
        let ambient = "declare global {\n  function onTick$(): void;\n  function b(): void;\n  \
                       function b(n: number): void;\n}\n";
        let lines = declare_lines(ambient, app);
        assert_eq!(
            lines.into_iter().collect::<Vec<_>>(),
            [("b".into(), 3), ("onTick$".into(), 2)]
        );
    }
}
