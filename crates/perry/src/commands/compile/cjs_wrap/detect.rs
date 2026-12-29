//! CommonJS-vs-ESM heuristic detection plus reserved-word filtering.

use perry_parser::reads::{self, AskPath};

/// Heuristic CJS detection. Same shape as
/// `perry-jsruntime/src/modules.rs::is_commonjs`. False negatives are
/// acceptable (the file just falls through to the existing ESM-only
/// pipeline); false positives on a real ESM file would be more painful but
/// require a file that uses neither `module.exports` nor `exports.` nor
/// `require(` — i.e., an ESM file that *also* contains those tokens. Real
/// hybrid cases are rare and would need a `"type": "module"` package.json
/// override, which is the next refinement if this trips a real package.
///
/// Issue #851: Rollup-bundled output (the `vitest/dist/chunks/*.js` shape)
/// has top-level ESM `import`/`export` statements AND inlined CJS bodies
/// (`module.exports = factory()`) deep inside nested IIFE helpers. Such
/// files are unambiguously ESM — the inner CJS tokens are just identifiers
/// inside function bodies. If we wrap them as CJS, the wrap moves the
/// top-level `import`/`export` *inside* the IIFE body and SWC errors with
/// `ImportExportInScript`. The guard below short-circuits the wrap when a
/// top-level `import`/`export` statement is detected.
/// The module format Node assigns a file before it looks at the syntax:
/// `.mjs`/`.mts` are ES modules and `.cjs`/`.cts` CommonJS; any other file
/// takes the `"type"` of its nearest package.json (`"module"` / `"commonjs"`).
/// `None` when nothing declares a format, and Node detects it from syntax.
pub(in crate::commands::compile) fn declared_module_format_is_esm(
    path: &std::path::Path,
) -> Option<bool> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("mjs" | "mts") => return Some(true),
        Some("cjs" | "cts") => return Some(false),
        _ => {}
    }
    // The nearest package.json decides, with or without a `"type"` field.
    let manifest = path
        .ancestors()
        .skip(1)
        .map(|dir| dir.join("package.json"))
        .find(|manifest| manifest.ask_is_file())?;
    let json: serde_json::Value =
        serde_json::from_str(&reads::read_to_string(manifest).ok()?).ok()?;
    match json.get("type").and_then(|kind| kind.as_str()) {
        Some("module") => Some(true),
        Some("commonjs") => Some(false),
        _ => None,
    }
}

pub(in crate::commands::compile) fn is_commonjs(source: &str) -> bool {
    // An empty (or whitespace-only) file is a valid CJS module exporting
    // `{}` — marker packages like react's `client-only` ship a 0-byte
    // index.js whose default import must resolve to the empty exports
    // object, which only the wrap provides.
    if source.trim().is_empty() {
        return true;
    }
    // ALL token scans run on comment/string-stripped source. Real packages
    // defeat raw-text scans in both directions: Next.js's
    // `setup-node-env.external.js` has the word "import " in a header
    // comment (which flipped the `require(` arm), and `next/dist/build/
    // utils.js` GENERATES an ESM server.js inside a template literal whose
    // column-0 `import path from 'node:path'` line made `has_top_level_esm`
    // classify the (thoroughly CJS) file as ESM — its bare `exports` then
    // threw a ReferenceError at module init.
    let stripped = strip_comments_and_strings(source);
    // ESM-at-the-top wins: a top-level `import`/`export` makes this an
    // ES module regardless of CJS patterns appearing deeper in the file.
    if has_top_level_esm(&stripped) || has_import_meta(&stripped) {
        return false;
    }
    if stripped.contains("module.exports")
        || stripped.contains("exports.")
        // Issue #5275: bracket / computed-string-literal CJS export forms —
        // `module['exports'] = …` / `module["exports"] = …` (default) and
        // `exports['name'] = …` / `exports["name"] = …` (named). These are
        // semantically identical to the dot forms (@colors/colors's
        // `lib/custom/trap.js` does `module['exports'] = function runTheTrap`).
        // Without recognizing them the file falls through to the ESM pipeline
        // and the bare `module`/`exports` identifiers throw at module init.
        //
        // NOTE: `strip_comments_and_strings` blanks the `'exports'` STRING
        // CONTENT (and its quotes) to spaces, leaving `module[          ]`, so
        // we can't match the quoted token against `stripped`. Scan for the
        // bracket-export shape on the original source via a regex that allows
        // whitespace where the stripper would have written spaces. A genuinely
        // dynamic `module[k]` (non-string-literal key) does NOT match.
        || has_bracket_cjs_export(source)
        // Issue #10435: abstract-logging defines the whole export through a
        // descriptor on the `module` object. The wrapper already implements
        // this correctly once selected; recognize the precise descriptor
        // shape so the bare `module` does not reach the ESM pipeline.
        || has_module_exports_descriptor(source, &stripped)
        // Issue #4872: tsc-compiled type-only modules (nestjs dist
        // `*.interface.js`) contain ONLY the interop marker
        // `Object.defineProperty(exports, "__esModule", { value: true });`
        // — no `exports.X =`, no `require(`. Without this arm they fall
        // through to the ESM pipeline, where the bare `exports` identifier
        // throws a ReferenceError at module init.
        || perry_perex::tooling::Regex::new(
            r"(?:^|[^A-Za-z0-9_$.])Object\s*\.\s*defineProperty\s*\(\s*(?:module\s*\.\s*)?exports\s*,",
        )
        .unwrap()
        .is_match(&stripped)
    {
        return true;
    }
    stripped.contains("require(") && !stripped.contains("import ")
}

/// Does the file at `path` run as CommonJS? [`is_commonjs`] knows the export
/// and `require` tokens. A file without one can still read the wrapper binding
/// `exports` or `module` as a value (`var base64 = exports;` in
/// @protobufjs/base64, `typeof exports` in UMD headers) or redeclare
/// `__dirname` or `__filename`, or `return` outside a function, and then the
/// format is observable: an ES module has no such binding, and there the
/// `return` is a syntax error. Node decides it by the
/// declared format, then by syntax: a file that is not declared an ES module
/// and has no ES module syntax (`import`/`export`, `import.meta`, top-level
/// `await`) is CommonJS.
pub(in crate::commands::compile) fn is_commonjs_file(source: &str, path: &std::path::Path) -> bool {
    let stripped = strip_comments_and_strings(source);
    if is_commonjs(source) {
        // A bundled ES module can hold CommonJS bodies in functions and load
        // the rest with `import(...)` alone: the declared format decides, and
        // without one a top-level `await` does, as in Node.
        return !has_top_level_esm_or(&stripped, true)
            || !declared_module_format_is_esm(path)
                .unwrap_or_else(|| has_top_level_await(source, path));
    }
    // The last questions parse the source. They look for `return` and `this`
    // in `source`: `stripped` can lose code behind a regular expression with a
    // quote.
    !has_top_level_esm(&stripped)
        && !has_import_meta(&stripped)
        && declared_module_format_is_esm(path) != Some(true)
        && !(stripped.contains("await") && has_top_level_await(source, path))
        && (reads_free_wrapper_binding(&stripped)
            || super::flat::redeclares_path_binding(source, path)
            || (source.contains("return")
                && super::flat::top_level_return(source, path) == Some(true))
            || (source.contains("this")
                && declared_or_installed_commonjs(path)
                && is_script_reading_this(source, path)))
}

/// Is the file declared CommonJS, or part of an installed package that declares
/// nothing? A top-level `this` alone selects only such a file: a script of the
/// program keeps the lowering's own object for it.
fn declared_or_installed_commonjs(path: &std::path::Path) -> bool {
    match declared_module_format_is_esm(path) {
        Some(esm) => !esm,
        None => path.components().any(|c| c.as_os_str() == "node_modules"),
    }
}

/// Does `source` read its top-level `this` and have no ES module syntax? The
/// parse answers both: the text searches can lose an `export`.
fn is_script_reading_this(source: &str, path: &std::path::Path) -> bool {
    use swc_ecma_ast as ast;
    use swc_ecma_visit::{Visit, VisitWith};

    struct ImportMeta(bool);
    impl Visit for ImportMeta {
        fn visit_meta_prop_expr(&mut self, meta: &ast::MetaPropExpr) {
            self.0 |= meta.kind == ast::MetaPropKind::ImportMeta;
        }
    }

    let name = super::analysis_filename(path, "topthis");
    perry_parser::parse_typescript(source, &name).is_ok_and(|module| {
        let mut meta = ImportMeta(false);
        module.visit_with(&mut meta);
        !meta.0
            && module
                .body
                .iter()
                .all(|item| matches!(item, ast::ModuleItem::Stmt(_)))
            && !awaits_at_top_level(&module)
            && perry_hir::lower::top_level_this(&module).read
    })
}

/// The format Node detects from the syntax of the file at `path`: an ES module
/// when its JavaScript holds an `import` or `export` declaration, `import.meta`
/// or a top-level `await`. Declarations that TypeScript erases do not count.
/// `None` when the file does not parse.
pub(in crate::commands::compile) fn module_syntax_is_esm(path: &std::path::Path) -> Option<bool> {
    use swc_ecma_ast as ast;
    use swc_ecma_visit::{Visit, VisitWith};

    struct ImportMeta(bool);
    impl Visit for ImportMeta {
        fn visit_meta_prop_expr(&mut self, node: &ast::MetaPropExpr) {
            self.0 |= node.kind == ast::MetaPropKind::ImportMeta;
        }
    }
    let erased = |decl: &ast::Decl| match decl {
        ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => true,
        ast::Decl::Class(class) => class.declare,
        ast::Decl::Fn(function) => function.declare,
        ast::Decl::Var(var) => var.declare,
        ast::Decl::TsEnum(decl) => decl.declare,
        ast::Decl::TsModule(module) => module.declare,
        ast::Decl::Using(_) => false,
    };
    let declares = |item: &ast::ModuleItem| match item {
        ast::ModuleItem::Stmt(_) => false,
        ast::ModuleItem::ModuleDecl(decl) => match decl {
            ast::ModuleDecl::Import(import) => !import.type_only,
            ast::ModuleDecl::ExportDecl(export) => !erased(&export.decl),
            ast::ModuleDecl::ExportNamed(export) => !export.type_only,
            ast::ModuleDecl::ExportAll(export) => !export.type_only,
            ast::ModuleDecl::ExportDefaultDecl(export) => {
                !matches!(export.decl, ast::DefaultDecl::TsInterfaceDecl(_))
            }
            // `import a = N.b` is a variable and `import a = require()`,
            // `export =` are CommonJS.
            ast::ModuleDecl::TsImportEquals(import) => import.is_export && !import.is_type_only,
            ast::ModuleDecl::TsExportAssignment(_) | ast::ModuleDecl::TsNamespaceExport(_) => false,
            ast::ModuleDecl::ExportDefaultExpr(_) => true,
        },
    };

    let source = reads::read_to_string(path).ok()?;
    // The compilation proper prints the warnings.
    let mut warnings = Vec::new();
    let name = path.to_string_lossy();
    let module =
        perry_parser::parse_typescript_with_warnings(&source, &name, &mut warnings).ok()?;
    let mut meta = ImportMeta(false);
    module.visit_with(&mut meta);
    Some(meta.0 || module.body.iter().any(declares) || awaits_at_top_level(&module))
}

/// Does `source` `await` outside every function (ES module syntax)?
fn has_top_level_await(source: &str, path: &std::path::Path) -> bool {
    perry_parser::parse_typescript(source, &path.to_string_lossy())
        .is_ok_and(|module| awaits_at_top_level(&module))
}

fn awaits_at_top_level(module: &swc_ecma_ast::Module) -> bool {
    use swc_ecma_ast as ast;
    use swc_ecma_visit::{Visit, VisitWith};

    struct TopLevelAwait(bool);
    impl Visit for TopLevelAwait {
        fn visit_await_expr(&mut self, _: &ast::AwaitExpr) {
            self.0 = true;
        }
        fn visit_for_of_stmt(&mut self, node: &ast::ForOfStmt) {
            self.0 |= node.is_await;
            node.visit_children_with(self);
        }
        fn visit_function(&mut self, _: &ast::Function) {}
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        fn visit_constructor(&mut self, _: &ast::Constructor) {}
        fn visit_getter_prop(&mut self, _: &ast::GetterProp) {}
        fn visit_setter_prop(&mut self, _: &ast::SetterProp) {}
    }

    let mut found = TopLevelAwait(false);
    module.visit_with(&mut found);
    found.0
}

/// Does the comment/string-masked `source` read `exports` or `module` as an
/// identifier? A property name (`a.exports`, `a?.module`), an object-literal
/// key or method name (`{ exports: 1 }`, `{ module() {} }`) and a TypeScript
/// module declaration (`module Foo {`, `declare module "x" {`, whose string
/// the masker blanks) are not reads of the binding, and neither is any use of
/// a name the file declares itself (`const module = {}`).
fn reads_free_wrapper_binding(source: &str) -> bool {
    fn is_ident(b: u8) -> bool {
        b == b'_' || b == b'$' || b.is_ascii_alphanumeric() || b >= 0x80
    }
    let declared = |name: &str| {
        perry_perex::tooling::Regex::new(&format!(
            r"(?:^|[^A-Za-z0-9_$.])(?:var|let|const|function|class)\s+{name}(?:[^A-Za-z0-9_$]|$)"
        ))
        .unwrap()
        .is_match(source)
    };
    let free = [
        ("exports", !declared("exports")),
        ("module", !declared("module")),
    ];
    let bytes = source.as_bytes();
    let prev_code = |at: usize| {
        bytes[..at]
            .iter()
            .rev()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
    };
    let next_code = |at: usize| {
        bytes[at..]
            .iter()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
    };
    let mut i = 0;
    while i < bytes.len() {
        if !is_ident(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_ident(bytes[i]) {
            i += 1;
        }
        let word = &source[start..i];
        if !free.iter().any(|&(name, free)| free && name == word) {
            continue;
        }
        let (prev, next) = (prev_code(start), next_code(i));
        if prev == Some(b'.') {
            continue;
        }
        if matches!(prev, Some(b'{' | b',')) && matches!(next, Some(b':' | b'(')) {
            continue;
        }
        if word == "module" && next.is_some_and(|b| b == b'{' || is_ident(b)) {
            continue;
        }
        return true;
    }
    false
}

/// `import.meta` also makes a file ESM, including Bun bundles whose only
/// imports are synchronous `import.meta.require` calls. Do not wrap those as
/// CommonJS and accidentally hoist their chunk dependencies.
fn has_import_meta(source: &str) -> bool {
    fn is_ident(c: char) -> bool {
        c.is_alphanumeric() || c == '_' || c == '$'
    }
    source.match_indices("import").any(|(start, _)| {
        let before = &source[..start];
        if before.ends_with(is_ident) || before.trim_end().ends_with('.') {
            return false;
        }
        let after = source[start + "import".len()..].trim_start();
        after.strip_prefix('.').is_some_and(|after| {
            after
                .trim_start()
                .strip_prefix("meta")
                .is_some_and(|after| !after.starts_with(is_ident))
        })
    })
}

/// Issue #5275: detect a bracket / computed-string-literal CJS export
/// assignment — `module['exports'] = …`, `module["exports"] = …`,
/// `exports['name'] = …`, `exports["name"] = …`, and the
/// `module.exports['name'] = …` variant. Requires the `=` (an assignment) so
/// a bare `module['exports']` read or a comment mention doesn't trip it, and
/// requires a string-literal key so a genuinely dynamic `module[k] = …` is
/// not matched. Matched on the ORIGINAL source because
/// `strip_comments_and_strings` blanks the quoted key.
fn has_bracket_cjs_export(source: &str) -> bool {
    // `module['exports'] = …` / `module["exports"] = …` (default export).
    let module_default =
        perry_perex::tooling::Regex::new(r#"\bmodule\[\s*['"]exports['"]\s*\]\s*="#).unwrap();
    // `exports['name'] = …` / `module.exports['name'] = …` (named export).
    let named = perry_perex::tooling::Regex::new(
        r#"\bexports\[\s*['"][A-Za-z_$][A-Za-z0-9_$]*['"]\s*\]\s*="#,
    )
    .unwrap();
    module_default.is_match(source) || named.is_match(source)
}

/// Detect `Object.defineProperty(module, "exports", descriptor)` in real code.
///
/// The code prefix is found in the comment/string-masked source so examples in
/// documentation do not count. The literal key is then read at the same byte
/// offset in the original source because the masker deliberately blanks string
/// contents while preserving positions.
fn has_module_exports_descriptor(source: &str, stripped: &str) -> bool {
    let prefix =
        perry_perex::tooling::Regex::new(r"\bObject\s*\.\s*defineProperty\s*\(\s*module\s*,")
            .unwrap();
    prefix.find_iter(stripped).any(|matched| {
        let Some(rest) = source.get(matched.end()..) else {
            return false;
        };
        let rest = skip_js_trivia(rest);
        ["'exports'", "\"exports\""]
            .into_iter()
            .filter_map(|literal| rest.strip_prefix(literal))
            .any(|after| skip_js_trivia(after).starts_with(','))
    })
}

/// Skip whitespace and comments where JavaScript permits trivia between
/// arguments. An unterminated comment consumes the rest of the source.
fn skip_js_trivia(mut source: &str) -> &str {
    loop {
        source = source.trim_start();
        if let Some(comment) = source.strip_prefix("//") {
            let Some(end) =
                comment.find(|ch: char| matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
            else {
                return "";
            };
            source = &comment[end..];
            continue;
        }
        if let Some(comment) = source.strip_prefix("/*") {
            let Some(end) = comment.find("*/") else {
                return "";
            };
            source = &comment[end + 2..];
            continue;
        }
        return source;
    }
}

/// Tells the code of a source from the text it holds: a scan for a statement
/// also finds it in a comment, a string or a template literal, where it is none.
pub(super) struct CodeText<'a> {
    source: &'a str,
    masked: std::cell::OnceCell<String>,
}

impl<'a> CodeText<'a> {
    pub(super) fn of(source: &'a str) -> Self {
        Self {
            source,
            masked: Default::default(),
        }
    }

    /// Does the first word of `range` stand in code?
    pub(super) fn holds(&self, range: std::ops::Range<usize>) -> bool {
        let word = |b: u8| b == b'_' || b == b'$' || b.is_ascii_alphanumeric();
        let bytes = &self.source.as_bytes()[range.clone()];
        let Some(at) = bytes.iter().position(|b| word(*b)) else {
            return false;
        };
        let masked = (self.masked).get_or_init(|| strip_comments_and_strings(self.source));
        masked.as_bytes().get(range.start + at) == bytes.get(at)
    }
}

/// Replace comment bodies and string/template-literal contents with spaces
/// so token scans (`require(`, `import `) only see real code. Same scanner
/// shape as `looks_like_es_module` in perry-parser, including the
/// regex-literal tracking — a regex containing an unescaped quote (e.g.
/// `/['"]/` in vendored minified bundles like comment-json) would otherwise
/// desync the string state and mask the rest of the file, hiding a trailing
/// `module.exports = …`.
pub(crate) fn strip_comments_and_strings(source: &str) -> String {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Code,
        Str(u8),
        LineComment,
        BlockComment,
    }

    fn is_ident(b: u8) -> bool {
        b == b'_' || b == b'$' || b.is_ascii_alphanumeric()
    }

    // A `/` starts a regex literal (not division) when the preceding token
    // cannot end an expression. Mirrors perry-parser's heuristic.
    fn regex_can_start_here(bytes: &[u8], slash_at: usize) -> bool {
        let mut i = slash_at;
        while i > 0 {
            i -= 1;
            match bytes[i] {
                b' ' | b'\t' | b'\r' | b'\n' => continue,
                b'=' | b'(' | b',' | b':' | b'[' | b'!' | b'&' | b'|' | b'?' | b'{' | b'}'
                | b';' | b'+' | b'-' | b'*' | b'%' | b'~' | b'^' | b'<' | b'>' => return true,
                c if is_ident(c) => {
                    let end = i + 1;
                    let mut start = end;
                    while start > 0 && is_ident(bytes[start - 1]) {
                        start -= 1;
                    }
                    return matches!(
                        &bytes[start..end],
                        b"return"
                            | b"typeof"
                            | b"instanceof"
                            | b"in"
                            | b"of"
                            | b"case"
                            | b"do"
                            | b"else"
                            | b"void"
                            | b"delete"
                            | b"throw"
                            | b"new"
                            | b"yield"
                            | b"await"
                    );
                }
                _ => return false,
            }
        }
        true
    }

    // Returns the index just past the closing `/`, or None if no regex
    // terminator is found on this line (then it was division after all).
    fn skip_regex_literal(bytes: &[u8], slash_at: usize) -> Option<usize> {
        let mut i = slash_at + 1;
        let mut in_class = false;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'\n' => return None,
                b'[' => {
                    in_class = true;
                    i += 1;
                }
                b']' => {
                    in_class = false;
                    i += 1;
                }
                b'/' if !in_class => return Some(i + 1),
                _ => i += 1,
            }
        }
        None
    }

    let bytes = source.as_bytes();
    let mut out = vec![b' '; bytes.len()];
    let mut state = State::Code;
    let mut i = 0;
    // Open `${…}` template interpolations: each entry is the `{`-nesting
    // depth inside that interpolation. The interpolation body is real code
    // (left unmasked) and may itself contain nested template literals —
    // next/dist/build/utils.js generates server.js via
    // `` `${moduleType ? `import …` : `const …`}` `` and a non-nesting
    // scanner ends the outer template at the first INNER backtick,
    // unmasking the generated `import` lines.
    let mut template_interp_depth: Vec<u32> = Vec::new();
    while i < bytes.len() {
        match state {
            State::Code => {
                if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
                    state = State::Str(bytes[i]);
                    i += 1;
                } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                    state = State::LineComment;
                    i += 2;
                } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    state = State::BlockComment;
                    i += 2;
                } else if bytes[i] == b'/' && regex_can_start_here(bytes, i) {
                    // Regex literal: mask its body (it may contain quotes)
                    // but keep scanning code after it.
                    match skip_regex_literal(bytes, i) {
                        Some(end) => i = end,
                        None => {
                            out[i] = bytes[i];
                            i += 1;
                        }
                    }
                } else if bytes[i] == b'{' {
                    if let Some(depth) = template_interp_depth.last_mut() {
                        *depth += 1;
                    }
                    out[i] = bytes[i];
                    i += 1;
                } else if bytes[i] == b'}' {
                    match template_interp_depth.last_mut() {
                        Some(0) => {
                            // Close of a `${…}` — resume the template literal.
                            template_interp_depth.pop();
                            state = State::Str(b'`');
                            i += 1;
                        }
                        Some(depth) => {
                            *depth -= 1;
                            out[i] = bytes[i];
                            i += 1;
                        }
                        None => {
                            out[i] = bytes[i];
                            i += 1;
                        }
                    }
                } else {
                    out[i] = bytes[i];
                    i += 1;
                }
            }
            State::Str(quote) => {
                if bytes[i] == b'\\' {
                    i += 2;
                } else if quote == b'`' && bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'{') {
                    // `${` — interpolation body is code (and may nest).
                    template_interp_depth.push(0);
                    state = State::Code;
                    i += 2;
                } else {
                    if bytes[i] == quote {
                        state = State::Code;
                    }
                    i += 1;
                }
            }
            State::LineComment => {
                if bytes[i] == b'\n' {
                    state = State::Code;
                    out[i] = b'\n';
                }
                i += 1;
            }
            State::BlockComment => {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    state = State::Code;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        }
    }
    // SAFETY-free: `out` is pure ASCII spaces plus bytes copied verbatim
    // from `source` at their original positions, so it remains valid UTF-8
    // except where a multi-byte char was partially masked — use lossy
    // conversion to stay safe.
    String::from_utf8_lossy(&out).into_owned()
}

/// Returns true if `source` contains a top-level (bracket-depth-0) `import` /
/// `export` statement — a strong signal that this file is an ES module
/// regardless of any `module.exports`-style content deeper in nested function
/// bodies. Expects `source` to have already been run through
/// `strip_comments_and_strings`, so comment and string-literal contexts are
/// masked to spaces and never trip a false match.
///
/// We track bracket depth (`()[]{}`) and statement starts rather than scanning
/// line-by-line. A line-start scan suffices for pretty-printed bundles but
/// MISSES minified ones: issue #5498's esbuild ESM bundle (the OpenAI Codex
/// CLI) joins every top-level statement onto one giant line, so its real
/// `import{createRequire as NDe}from"module"` lands mid-line as
/// `…})();import{createRequire…}…` — never at a line start. A minifier still
/// separates statements with `;`/`}`, so a statement-aware scan at depth 0
/// finds it while continuing to ignore `import`/`export` tokens nested inside
/// function bodies (an indented dynamic `import('./x')` stays at depth ≥ 1).
///
/// Worst case is a false positive on a pathological file whose only top-level
/// `import`/`export` lives inside a string literal that `strip_comments_and_strings`
/// failed to mask (e.g. a desynced regex); we accept that risk since the
/// alternative is `ImportExportInScript` on real Rollup/esbuild output.
///
/// A statement that starts with `import(...)` is no such syntax: the call is an
/// expression that any script may contain.
pub fn has_top_level_esm(source: &str) -> bool {
    has_top_level_esm_or(source, false)
}

/// [`has_top_level_esm`], or, with `import_calls`, a top-level statement that
/// starts with `import(...)`.
fn has_top_level_esm_or(source: &str, import_calls: bool) -> bool {
    fn is_ident_start(b: u8) -> bool {
        b == b'_' || b == b'$' || b.is_ascii_alphabetic()
    }
    fn is_ident_byte(b: u8) -> bool {
        b == b'_' || b == b'$' || b.is_ascii_alphanumeric()
    }

    let bytes = source.as_bytes();
    let mut depth: i32 = 0;
    // True when the next identifier read begins a statement: at start of
    // input, or just after `;`, `{`, `}`, or a newline. Whitespace and
    // comments (already masked to spaces) preserve it.
    let mut stmt_start = true;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b'\r' => i += 1,
            b'\n' | b';' => {
                stmt_start = true;
                i += 1;
            }
            b'{' => {
                depth += 1;
                stmt_start = true;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                stmt_start = true;
                i += 1;
            }
            b'(' | b'[' => {
                depth += 1;
                stmt_start = false;
                i += 1;
            }
            b')' | b']' => {
                depth -= 1;
                stmt_start = false;
                i += 1;
            }
            b if is_ident_start(b) => {
                let start = i;
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if stmt_start && depth == 0 {
                    let word = &source[start..i];
                    let call = word == "import" && source[i..].trim_start().starts_with('(');
                    if (word == "import" || word == "export")
                        && (!call || import_calls)
                        && starts_with_esm_keyword(&source[start..], word)
                    {
                        return true;
                    }
                }
                stmt_start = false;
            }
            _ => {
                stmt_start = false;
                i += 1;
            }
        }
    }
    false
}

/// Returns true when a depth-zero statement assigns `module.exports`.
///
/// The input must already have comments and string/template contents masked by
/// [`strip_comments_and_strings`]. This is deliberately narrower than
/// [`is_commonjs`]: callers use it to distinguish a real top-level CommonJS
/// epilogue from Rollup-style ESM that merely contains `module.exports` inside
/// a nested factory.
pub(in crate::commands::compile) fn has_top_level_module_exports_assignment(source: &str) -> bool {
    fn is_ident_start(b: u8) -> bool {
        b == b'_' || b == b'$' || b.is_ascii_alphabetic()
    }
    fn is_ident_byte(b: u8) -> bool {
        b == b'_' || b == b'$' || b.is_ascii_alphanumeric()
    }
    fn skip_space(bytes: &[u8], mut i: usize) -> usize {
        while bytes
            .get(i)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        {
            i += 1;
        }
        i
    }

    let bytes = source.as_bytes();
    let mut depth: i32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            b if is_ident_start(b) => {
                let start = i;
                i += 1;
                while i < bytes.len() && is_ident_byte(bytes[i]) {
                    i += 1;
                }
                if depth != 0 || &bytes[start..i] != b"module" {
                    continue;
                }
                let mut cursor = skip_space(bytes, i);
                if bytes.get(cursor) != Some(&b'.') {
                    continue;
                }
                cursor = skip_space(bytes, cursor + 1);
                let exports_end = cursor + b"exports".len();
                if bytes.get(cursor..exports_end) != Some(b"exports")
                    || bytes.get(exports_end).is_some_and(|b| is_ident_byte(*b))
                {
                    continue;
                }
                cursor = skip_space(bytes, exports_end);
                if bytes.get(cursor) == Some(&b'=')
                    && !matches!(bytes.get(cursor + 1), Some(b'=' | b'>'))
                {
                    return true;
                }
            }
            _ => i += 1,
        }
    }
    false
}

/// Returns true if `source` (expected to already be comment/string-stripped
/// via [`strip_comments_and_strings`]) contains a top-level TypeScript
/// `namespace X { … }` / legacy `module X { … }` declaration with a REAL
/// (non-ambient) body — i.e. NOT `declare namespace X { … }`, which is
/// type-only and never emits runtime code, so it can't be the cause of a
/// namespace/function declaration-merge going missing at runtime.
///
/// Line-anchored rather than depth-tracked, unlike [`has_top_level_esm`]: a
/// `namespace`/`module` block is hand-authored (or `tsc`-emitted) TypeScript
/// source, never a minified bundle, so it is always written starting its own
/// line. Requiring the `{` to follow the (possibly dotted) namespace name on
/// the SAME statement, with only whitespace/dots in between, keeps this from
/// matching ordinary CommonJS `module.exports = { … }` — there `module` is
/// followed immediately by `.`, never by whitespace then an identifier.
///
/// Used together with [`has_top_level_export_equals`] (#10662): a package
/// like `agent-base` merges `namespace createAgent { export class Agent
/// extends EventEmitter { … } }` onto a same-named `function createAgent()`
/// and exports the merged value via `export = createAgent`. Perry's HIR
/// lowers the namespace's exported members as static-field-set init
/// statements against a synthetic class entity that does not end up being
/// the SAME runtime object `export =` exports — so a downstream `class X
/// extends pkg.Agent` sees `pkg.Agent` as `undefined` and throws "Class
/// extends value is not a constructor" (axios's `https-proxy-agent` →
/// `agent-base` dependency chain). Node can't run this non-erasable TS
/// syntax directly either (`--experimental-strip-types` rejects `namespace`/
/// `export =`), so a package built this way is NEVER executed from its raw
/// `.ts` source in practice — only via its compiled emit. Detecting the
/// shape and falling back to that emit (see `is_hybrid_cjs_emit_input` in
/// `resolve.rs`) matches what Node actually runs, instead of attempting to
/// correctly implement namespace/function declaration merging.
pub(in crate::commands::compile) fn has_top_level_namespace_or_module_block(source: &str) -> bool {
    let re = perry_perex::tooling::Regex::new(
        r"(?m)^[ \t]*(declare\s+)?(?:export\s+)?(?:namespace|module)\s+[A-Za-z_$][\w$]*(?:\s*\.\s*[A-Za-z_$][\w$]*)*\s*\{",
    )
    .expect("valid namespace/module regex");
    re.captures_iter(source).any(|cap| cap.get(1).is_none())
}

/// Returns true if `source` (comment/string-stripped) contains a top-level
/// TypeScript `export = <expr>;` statement — the CJS-interop export form a
/// namespace-merged package like `agent-base` uses instead of `module.exports
/// = …` (see [`has_top_level_namespace_or_module_block`], #10662). The
/// trailing character class excludes `export ==`/`export =>`; neither is
/// valid syntax here, but the exclusion costs nothing and avoids relying on
/// lookahead, which the `regex` crate doesn't support.
pub(in crate::commands::compile) fn has_top_level_export_equals(source: &str) -> bool {
    let re = perry_perex::tooling::Regex::new(r"(?m)^[ \t]*export\s*=[\s\w$(\[{]")
        .expect("valid export= regex");
    re.is_match(source)
}

/// Returns true if `line` starts with `keyword` followed by a character
/// that can legally begin an `import`/`export` statement's continuation:
/// space, `{`, `*` (export only), `"`, `'`, or `(` (dynamic import). We
/// reject identifier-continuation characters (a-z, A-Z, 0-9, `_`, `$`) so
/// e.g. `exports.foo = …` does NOT match `export`, and `importMap = …`
/// does NOT match `import`.
pub fn starts_with_esm_keyword(line: &str, keyword: &str) -> bool {
    if let Some(rest) = line.strip_prefix(keyword) {
        match rest.chars().next() {
            None => false,
            Some(c) => {
                // Reject identifier-continuation: this is a different word
                // (`exports`, `importMap`, etc.), not the keyword.
                if c.is_alphanumeric() || c == '_' || c == '$' {
                    return false;
                }
                // Whitespace, `{`, `*`, `"`, `'`, `(` all legally follow
                // `import` or `export` — accept.
                matches!(c, ' ' | '\t' | '{' | '*' | '"' | '\'' | '(')
            }
        }
    } else {
        false
    }
}

/// JS reserved words that cannot be used as binding identifiers (e.g.
/// in `const X = ...`). Used by `extract_exports_from_source` to skip
/// CJS-style `module.exports.X = ...` patterns where `X` is a keyword —
/// emitting `export const <keyword> = _cjs.<keyword>;` would fail to
/// parse. `default` (pino's `module.exports.default = pino` interop
/// pattern) is the common real-world case; the rest are filtered
/// defensively. Contextual keywords (`async`, `arguments`, `eval`, `as`,
/// `from`, `of`) are legal identifiers and not included.
pub fn is_js_reserved_word(name: &str) -> bool {
    matches!(
        name,
        "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "import"
            | "in"
            | "instanceof"
            | "new"
            | "null"
            | "return"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
            | "let"
            | "static"
            | "implements"
            | "interface"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "await"
    )
}

#[cfg(test)]
mod import_meta_tests {
    use super::is_commonjs;

    #[test]
    fn import_meta_require_is_esm_without_import_declarations() {
        for source in [
            "const chunk = import.meta.require('./chunk.js');",
            "const chunk = import.meta['require']('./chunk.js');",
            "function load() { return import /* gap */ . meta.require('./chunk.js'); }",
        ] {
            assert!(!is_commonjs(source), "{source}");
        }
        for source in [
            "const text = 'import.meta'; module.exports = require('./chunk.js');",
            "// import.meta\nmodule.exports = require('./chunk.js');",
            "const text = object.import.meta; module.exports = require('./chunk.js');",
        ] {
            assert!(is_commonjs(source), "{source}");
        }
    }
}

#[cfg(test)]
mod declared_format_tests {
    use super::{declared_module_format_is_esm, module_syntax_is_esm};

    #[test]
    fn syntax_that_typescript_erases_is_no_es_module_syntax() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("main.ts");
        for (source, esm) in [
            ("export {};", Some(true)),
            ("console.log(import.meta.url);", Some(true)),
            ("function f() { return import.meta; }", Some(true)),
            ("import \"node:fs\";", Some(true)),
            ("import { type A } from \"./a\";", Some(true)),
            ("export { type A }; type A = 1;", Some(true)),
            ("export const a = 1;", Some(true)),
            ("await 1;", Some(true)),
            ("console.log(1);", Some(false)),
            ("import type { A } from \"./a\";", Some(false)),
            ("export type A = 1; export interface B {}", Some(false)),
            ("export declare const a: number;", Some(false)),
            ("export default interface A {}", Some(false)),
            ("export default class {}", Some(true)),
            ("import(\"node:fs\");", Some(false)),
            ("async () => { await 1; };", Some(false)),
            (
                "import A = N.x; namespace N { export const x = 1; }",
                Some(false),
            ),
            (
                "export import A = N.x; namespace N { export const x = 1; }",
                Some(true),
            ),
            ("import fs = require(\"node:fs\");", Some(false)),
            ("export = 1;", Some(false)),
            ("#!/usr/bin/env node\nexport {};", Some(true)),
            ("let = = 1", None),
        ] {
            std::fs::write(&path, source).expect("source");
            assert_eq!(module_syntax_is_esm(&path), esm, "{source}");
        }
    }

    #[test]
    fn extension_then_nearest_package_type_declares_the_format() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let nested = root.join("cjs");
        let plain = root.join("plain");
        std::fs::create_dir_all(&nested).expect("nested dir");
        std::fs::create_dir_all(&plain).expect("plain dir");
        std::fs::write(root.join("package.json"), r#"{ "type": "module" }"#)
            .expect("root manifest");
        std::fs::write(nested.join("package.json"), r#"{ "type": "commonjs" }"#)
            .expect("nested manifest");
        std::fs::write(plain.join("package.json"), r#"{ "name": "plain" }"#)
            .expect("plain manifest");

        assert_eq!(
            declared_module_format_is_esm(&root.join("main.ts")),
            Some(true)
        );
        assert_eq!(
            declared_module_format_is_esm(&nested.join("main.ts")),
            Some(false)
        );
        // The nearest manifest decides even without a "type": syntax then does.
        assert_eq!(declared_module_format_is_esm(&plain.join("main.ts")), None);
        // The extension wins over any manifest.
        assert_eq!(
            declared_module_format_is_esm(&nested.join("main.mts")),
            Some(true)
        );
        assert_eq!(
            declared_module_format_is_esm(&root.join("main.cts")),
            Some(false)
        );
    }
}
