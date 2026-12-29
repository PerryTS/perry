//! TypeScript parser wrapper using SWC
//!
//! This crate provides a high-level interface to parse TypeScript source code
//! into an AST using the SWC parser, with integrated diagnostic support.

#![forbid(unsafe_code)]

use anyhow::Result;
use perry_diagnostics::{Diagnostic, DiagnosticCode, Diagnostics, FileId, SourceCache, Span};
use std::path::Path;
use swc_common::{BytePos, FileName, SourceMap, input::StringInput, sync::Lrc};
use swc_ecma_ast::{Module, ModuleItem, Program, Script};
use swc_ecma_parser::{
    EsSyntax, Parser, Syntax, TsSyntax,
    error::{Error, SyntaxError},
    lexer::Lexer,
};
use swc_ecma_visit::{VisitMut, VisitMutWith};

pub mod defines;
mod function_params;
pub mod reads;
pub use function_params::{function_parameter_patterns, into_function_parameter_patterns};

// Re-export AST types for consumers that need to inspect the AST
pub use swc_ecma_ast;

// Re-export Spanned trait for getting spans from AST nodes
pub use swc_common::Spanned;

/// Why a file does not parse, and where: a span of the source as the caller
/// gave it, 1-based as every SWC span.
#[derive(Debug)]
pub struct SyntaxFailure {
    pub message: String,
    pub span: swc_common::Span,
}

impl std::fmt::Display for SyntaxFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Parse error: {}", self.message)
    }
}

impl std::error::Error for SyntaxFailure {}

/// Result of parsing a TypeScript file.
#[derive(Debug)]
pub struct ParseResult {
    /// The parsed AST module
    pub module: Module,
    /// The file ID in the source cache
    pub file_id: FileId,
    /// Any diagnostics (parse warnings, etc.)
    pub diagnostics: Diagnostics,
}

/// Parse TypeScript source code into an AST Module with diagnostic support.
///
/// This function parses TypeScript source code, adds it to the source cache,
/// and returns both the AST and any diagnostics encountered during parsing.
///
/// # Arguments
///
/// * `source` - The TypeScript source code to parse
/// * `filename` - The filename for error reporting
/// * `cache` - The source cache to add the file to
///
/// # Returns
///
/// A `ParseResult` containing the AST, file ID, and any diagnostics.
pub fn parse_typescript_with_cache(
    source: &str,
    filename: &str,
    cache: &mut SourceCache,
) -> Result<ParseResult> {
    let unicode_source = normalize_unicode_identifier_escapes_with_metadata(source);
    let class_source = normalize_swc_class_syntax_with_metadata(&unicode_source.source);
    let normalized = unicode_source.then(class_source);
    let parse_source = &normalized.source;
    // Add the source to the cache
    let file_id = cache.add_file(filename, source.to_string());

    // Create SWC source map (separate from our cache, used internally by SWC)
    let source_map: Lrc<SourceMap> = Default::default();
    let source_file = source_map.new_source_file(
        Lrc::new(FileName::Custom(filename.to_string())),
        parse_source.clone(),
    );
    let mut diagnostics = Diagnostics::new();

    let (mut module, errors) =
        parse_source_file_with_typescript_fallback(&source_file, filename, &parse_source)
            .map_err(|e| normalized.failure(&e, source_file.start_pos))?;
    normalized.remap_module_spans(&mut module, source_file.start_pos);
    // Collect recoverable errors as warnings
    for error in errors {
        let span = normalized.perry_span(error.span(), source_file.start_pos, file_id);
        diagnostics.push(
            Diagnostic::warning(
                DiagnosticCode::ParseError,
                format!("{}", error.kind().msg()),
            )
            .with_span(span)
            .build(),
        );
    }

    Ok(ParseResult {
        module,
        file_id,
        diagnostics,
    })
}

/// Parse TypeScript source code into an AST Module (legacy API).
///
/// This is the original parsing function for backward compatibility.
/// For new code, prefer `parse_typescript_with_cache` for better diagnostics.
pub fn parse_typescript(source: &str, filename: &str) -> Result<Module> {
    let mut warnings = Vec::new();
    let module = parse_typescript_with_warnings(source, filename, &mut warnings)?;
    for warning in warnings {
        eprintln!("{warning}");
    }
    Ok(module)
}

/// [`parse_typescript`] that returns each recoverable-error warning line in
/// `warnings` instead of printing it, so a caller running on a worker thread
/// can print them in its own order.
pub fn parse_typescript_with_warnings(
    source: &str,
    filename: &str,
    warnings: &mut Vec<String>,
) -> Result<Module> {
    let unicode_source = normalize_unicode_identifier_escapes_with_metadata(source);
    let class_source = normalize_swc_class_syntax_with_metadata(&unicode_source.source);
    let normalized = unicode_source.then(class_source);
    let parse_source = &normalized.source;
    let source_map: Lrc<SourceMap> = Default::default();
    let source_file = source_map.new_source_file(
        Lrc::new(FileName::Custom(filename.to_string())),
        parse_source.clone(),
    );

    let (mut module, errors) =
        parse_source_file_with_typescript_fallback(&source_file, filename, &source_file.src)
            .map_err(|e| normalized.failure(&e, source_file.start_pos))?;
    normalized.remap_module_spans(&mut module, source_file.start_pos);
    // Check for recoverable errors
    for error in errors {
        let span = normalized.swc_span(error.span(), source_file.start_pos);
        let before = &source.as_bytes()[..source.len().min(span.lo.0.saturating_sub(1) as usize)];
        let line = before.iter().filter(|byte| **byte == b'\n').count() + 1;
        warnings.push(format!(
            "Parse warning: {filename}:{line}: {}",
            error.kind().msg()
        ));
    }

    Ok(module)
}

fn parser_for_source_file_with_syntax<'a>(
    source_file: &'a swc_common::SourceFile,
    syntax: Syntax,
) -> Parser<Lexer<'a>> {
    let lexer = Lexer::new(
        syntax,
        swc_ecma_ast::EsVersion::Es2022,
        StringInput::from(source_file),
        None,
    );
    Parser::new_from(lexer)
}

/// The module and the errors the parser recovered from.
fn parse_source_file_with_typescript_fallback(
    source_file: &swc_common::SourceFile,
    filename: &str,
    source: &str,
) -> swc_ecma_parser::PResult<(Module, Vec<Error>)> {
    let syntax = syntax_for_filename(filename);
    let is_typescript = matches!(syntax, Syntax::Typescript(_));
    let mut parser = parser_for_source_file_with_syntax(source_file, syntax);

    match parse_module_or_script(&mut parser, filename) {
        Ok(parsed) => Ok(parsed),
        Err(first_error) => {
            if !is_typescript && source_looks_like_typescript(source) {
                let mut retry_parser = parser_for_source_file_with_syntax(
                    source_file,
                    typescript_syntax_for_filename(filename),
                );
                if let Ok(parsed) = parse_module_or_script(&mut retry_parser, filename) {
                    return Ok(parsed);
                }
            }
            Err(first_error)
        }
    }
}

/// Strip the optional import query/hash suffix (`./mod.ts?inline`,
/// `mod.wasm#section`) from a filename to recover the bare path for extension
/// detection.
///
/// A Windows extended-length ("verbatim") path begins with the literal `\\?\`
/// prefix — exactly what `std::fs::canonicalize` returns on Windows. The `?` in
/// that prefix must not be mistaken for the start of a query string, or the
/// path would be truncated to `\\` and the real `.ts`/`.tsx` extension lost,
/// making every `.ts` file parse as plain JavaScript (issue #5228). Strip the
/// verbatim prefix before splitting so only a genuine trailing query is removed.
fn path_for_extension_check(filename: &str) -> &str {
    let path = filename.strip_prefix(r"\\?\").unwrap_or(filename);
    path.split(['?', '#']).next().unwrap_or(path)
}

fn syntax_for_filename(filename: &str) -> Syntax {
    let path = path_for_extension_check(filename);
    let lower_path = path.to_ascii_lowercase();
    if lower_path.ends_with(".ts")
        || lower_path.ends_with(".tsx")
        || lower_path.ends_with(".mts")
        || lower_path.ends_with(".cts")
    {
        typescript_syntax_for_path(&lower_path)
    } else {
        Syntax::Es(EsSyntax {
            jsx: lower_path.ends_with(".jsx"),
            decorators: true,
            decorators_before_export: true,
            export_default_from: true,
            import_attributes: true,
            explicit_resource_management: true,
            ..Default::default()
        })
    }
}

fn typescript_syntax_for_filename(filename: &str) -> Syntax {
    let path = path_for_extension_check(filename);
    typescript_syntax_for_path(&path.to_ascii_lowercase())
}

fn typescript_syntax_for_path(path: &str) -> Syntax {
    Syntax::Typescript(TsSyntax {
        tsx: path.ends_with(".tsx"),
        decorators: true,
        dts: false,
        no_early_errors: false,
        disallow_ambiguous_jsx_like: false,
    })
}

fn strip_comments_and_strings(source: &str) -> String {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Code,
        String(u8),
        LineComment,
        BlockComment,
    }

    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let mut state = State::Code;
    while i < bytes.len() {
        match state {
            State::Code => {
                if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
                    state = State::String(bytes[i]);
                    out.push(' ');
                    i += 1;
                } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                    state = State::LineComment;
                    out.push(' ');
                    out.push(' ');
                    i += 2;
                } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    state = State::BlockComment;
                    out.push(' ');
                    out.push(' ');
                    i += 2;
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
            State::String(quote) => {
                if bytes[i] == b'\\' {
                    out.push(' ');
                    i += 1;
                    if i < bytes.len() {
                        let ch = source[i..].chars().next().unwrap();
                        out.push(if ch == '\n' { '\n' } else { ' ' });
                        i += ch.len_utf8();
                    }
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    if bytes[i] == quote {
                        state = State::Code;
                    }
                    out.push(if ch == '\n' { '\n' } else { ' ' });
                    i += ch.len_utf8();
                }
            }
            State::LineComment => {
                let ch = source[i..].chars().next().unwrap();
                if bytes[i] == b'\n' {
                    state = State::Code;
                    out.push('\n');
                } else {
                    out.push(' ');
                }
                i += ch.len_utf8();
            }
            State::BlockComment => {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    out.push(' ');
                    out.push(' ');
                    i += 2;
                    state = State::Code;
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    out.push(if ch == '\n' { '\n' } else { ' ' });
                    i += ch.len_utf8();
                }
            }
        }
    }
    out
}

fn source_looks_like_typescript(source: &str) -> bool {
    let stripped = strip_comments_and_strings(source);
    stripped.contains("):")
        || stripped.contains(": number")
        || stripped.contains(": string")
        || stripped.contains(": boolean")
        || stripped.contains(": Promise")
        || stripped.contains(": void")
        || stripped.contains(": any")
        || stripped.contains(": unknown")
        || stripped.contains(": bigint")
        || stripped.contains(": symbol")
        || stripped.contains(": object")
        || stripped.contains(" as ")
        || stripped.contains("interface ")
        || stripped.contains("type ")
        || stripped.contains("enum ")
}

fn parse_module_or_script(
    parser: &mut Parser<Lexer<'_>>,
    filename: &str,
) -> swc_ecma_parser::PResult<(Module, Vec<Error>)> {
    let module = if should_parse_unambiguous_program(filename) {
        // Let SWC's lexer and parser identify real top-level module items. In
        // particular, this keeps template expressions, nested templates, and
        // regex literals synchronized without maintaining a second partial
        // JavaScript lexer here.
        parser.parse_program().map(program_to_module)?
    } else {
        parser.parse_module()?
    };
    let mut errors = parser.take_errors();
    // The parser recovers from a body the source ends in, as if it were
    // closed. That program is not the one that was written: `for (;;) {` runs
    // for ever.
    match errors.iter().position(
        |error| matches!(error.kind(), SyntaxError::Expected(_, found) if found == "<eof>"),
    ) {
        Some(index) => Err(errors.swap_remove(index)),
        None => Ok((module, errors)),
    }
}

fn should_parse_unambiguous_program(filename: &str) -> bool {
    let path = path_for_extension_check(filename);
    if !(path.ends_with(".js") || path.ends_with(".cjs") || path.ends_with(".jsx")) {
        return false;
    }
    path.ends_with(".cjs") || !file_is_in_esm_package_context(path)
}

/// Whether `filename` is an ES module purely by its module FORMAT — i.e.
/// independent of in-file `import`/`export` syntax or a `"use strict"`
/// directive, which the caller weighs separately. An explicit ESM extension
/// (`.mjs`/`.mts`) is always a module; a CommonJS extension (`.cjs`/`.cts`) is
/// never a module by format (Node treats it as CommonJS even under
/// `"type":"module"`); an ambiguous extension (`.js`/`.ts`/`.jsx`/`.tsx`) is a
/// module when it sits in an ESM package context (`"type":"module"` /
/// conditional-export map). Mirrors the format half of Node's CJS-vs-ESM
/// detection and of `should_parse_unambiguous_program`'s package-context guard.
///
/// Module code is strict-mode code, so lowering consults this to decide the
/// runtime strictness of a file that carries no in-file module syntax (#6542):
/// a frozen-object write is a silent no-op in a sloppy CommonJS script but a
/// TypeError in an ESM/strict module.
pub fn file_is_es_module_by_format(filename: &str) -> bool {
    let path = path_for_extension_check(filename);
    if path.ends_with(".mjs") || path.ends_with(".mts") {
        return true;
    }
    if path.ends_with(".cjs") || path.ends_with(".cts") {
        return false;
    }
    file_is_in_esm_package_context(path)
}

fn file_is_in_esm_package_context(filename: &str) -> bool {
    use reads::AskPath;
    let path = Path::new(filename);
    let mut current = Path::new(filename).parent();
    while let Some(dir) = current {
        let package_json = dir.join("package.json");
        if package_json.ask_exists() {
            if let Ok(content) = reads::read_to_string(&package_json) {
                // Node stops at the nearest package scope. A nested
                // `{ "type": "commonjs" }` must not fall through to an
                // ancestor package that declares ESM.
                return package_json_declares_esm_context(&content, dir, path);
            }
        }
        current = dir.parent();
    }
    false
}

fn package_json_declares_esm_context(content: &str, package_dir: &Path, file_path: &Path) -> bool {
    let compact: String = content.chars().filter(|ch| !ch.is_whitespace()).collect();
    if compact.contains(r#""type":"module""#) {
        return true;
    }

    let relative = match file_path.strip_prefix(package_dir) {
        Ok(path) => path.to_string_lossy().replace('\\', "/"),
        Err(_) => return false,
    };
    let relative_dot = format!("./{relative}");
    let quoted_relative = format!(r#""{relative}""#);
    let quoted_relative_dot = format!(r#""{relative_dot}""#);
    let metadata_mentions_file =
        compact.contains(&quoted_relative) || compact.contains(&quoted_relative_dot);

    metadata_mentions_file && (compact.contains(r#""module":"#) || compact.contains(r#""import":"#))
}

fn script_to_module(script: Script) -> Module {
    Module {
        span: script.span,
        body: script.body.into_iter().map(ModuleItem::Stmt).collect(),
        shebang: script.shebang,
    }
}

fn program_to_module(program: Program) -> Module {
    match program {
        Program::Module(module) => module,
        Program::Script(script) => script_to_module(script),
    }
}

#[cfg(test)]
fn normalize_unicode_identifier_escapes(source: &str) -> String {
    normalize_unicode_identifier_escapes_with_metadata(source).source
}

fn normalize_unicode_identifier_escapes_with_metadata(source: &str) -> NormalizedSource {
    // The only edit this pass makes is replacing a `\u` escape found in code
    // position, so a source with no `\u` byte pair has nothing to rewrite.
    if !source.contains("\\u") {
        return NormalizedSource::unchanged(source);
    }
    scan_unicode_identifier_escapes(source)
}

fn scan_unicode_identifier_escapes(source: &str) -> NormalizedSource {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Code,
        String(u8),
        Regex { in_class: bool },
        LineComment,
        BlockComment,
    }

    fn hex_value(b: u8) -> Option<u32> {
        match b {
            b'0'..=b'9' => Some((b - b'0') as u32),
            b'a'..=b'f' => Some((b - b'a' + 10) as u32),
            b'A'..=b'F' => Some((b - b'A' + 10) as u32),
            _ => None,
        }
    }

    fn read_escape(bytes: &[u8], i: usize) -> Option<(char, usize)> {
        if bytes.get(i) != Some(&b'\\') || bytes.get(i + 1) != Some(&b'u') {
            return None;
        }
        if bytes.get(i + 2) == Some(&b'{') {
            let mut j = i + 3;
            let mut value = 0u32;
            let mut saw_digit = false;
            while let Some(&b) = bytes.get(j) {
                if b == b'}' {
                    if saw_digit {
                        return char::from_u32(value).map(|ch| (ch, j + 1));
                    }
                    return None;
                }
                value = value.checked_mul(16)?.checked_add(hex_value(b)?)?;
                saw_digit = true;
                j += 1;
            }
            return None;
        }
        let mut value = 0u32;
        for off in 2..6 {
            value = value
                .checked_mul(16)?
                .checked_add(hex_value(*bytes.get(i + off)?)?)?;
        }
        char::from_u32(value).map(|ch| (ch, i + 6))
    }

    #[derive(Clone, Copy)]
    enum LastSig {
        None,
        Char(u8),
        Ident { start: usize, end: usize },
    }

    fn is_ident_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
    }

    fn regex_allowed_after_keyword(word: &str) -> bool {
        matches!(
            word,
            "return"
                | "throw"
                | "case"
                | "delete"
                | "void"
                | "typeof"
                | "yield"
                | "await"
                | "else"
                | "do"
                | "in"
                | "of"
        )
    }

    fn last_sig_allows_regex(last: LastSig, source: &str) -> bool {
        match last {
            LastSig::None => true,
            LastSig::Char(b) => matches!(
                b,
                b'(' | b'{'
                    | b'['
                    | b'='
                    | b':'
                    | b','
                    | b';'
                    | b'!'
                    | b'?'
                    | b'+'
                    | b'-'
                    | b'*'
                    | b'%'
                    | b'&'
                    | b'|'
                    | b'^'
                    | b'~'
                    | b'<'
                    | b'>'
            ),
            LastSig::Ident { start, end } => regex_allowed_after_keyword(&source[start..end]),
        }
    }

    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let mut state = State::Code;
    let mut last_sig = LastSig::None;
    let mut edits = Vec::new();
    while i < bytes.len() {
        match state {
            State::Code => {
                if bytes[i].is_ascii_whitespace() {
                    let ch = source[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                } else if bytes[i] == b'\'' || bytes[i] == b'"' || bytes[i] == b'`' {
                    state = State::String(bytes[i]);
                    out.push(bytes[i] as char);
                    last_sig = LastSig::Char(bytes[i]);
                    i += 1;
                } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                    state = State::LineComment;
                    out.push('/');
                    out.push('/');
                    i += 2;
                } else if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    state = State::BlockComment;
                    out.push('/');
                    out.push('*');
                    i += 2;
                } else if bytes[i] == b'/' && last_sig_allows_regex(last_sig, source) {
                    state = State::Regex { in_class: false };
                    out.push('/');
                    last_sig = LastSig::Char(b'/');
                    i += 1;
                } else if let Some((ch, next)) = read_escape(bytes, i) {
                    let normalized_start = out.len();
                    out.push(ch);
                    edits.push(NormalizedSourceEdit {
                        original_start: i,
                        original_end: next,
                        normalized_start,
                        normalized_end: out.len(),
                    });
                    if ch == '_' || ch == '$' || ch.is_alphanumeric() {
                        last_sig = LastSig::Ident {
                            start: i,
                            end: next,
                        };
                    } else {
                        last_sig = LastSig::Char(b'\\');
                    }
                    i = next;
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    out.push(ch);
                    if bytes[i].is_ascii() && is_ident_byte(bytes[i]) {
                        let start = i;
                        i += 1;
                        while bytes.get(i).is_some_and(|b| is_ident_byte(*b)) {
                            out.push(bytes[i] as char);
                            i += 1;
                        }
                        last_sig = LastSig::Ident { start, end: i };
                    } else {
                        last_sig = LastSig::Char(bytes[i]);
                        i += ch.len_utf8();
                    }
                }
            }
            State::String(quote) => {
                if bytes[i] == b'\\' {
                    out.push('\\');
                    i += 1;
                    if i < bytes.len() {
                        let ch = source[i..].chars().next().unwrap();
                        out.push(ch);
                        i += ch.len_utf8();
                    }
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    out.push(ch);
                    if bytes[i] == quote {
                        state = State::Code;
                    }
                    i += ch.len_utf8();
                }
            }
            State::Regex { in_class } => {
                // Step by whole chars, never by bytes: `bytes[i] as char` widens a
                // single UTF-8 byte into a Latin-1 codepoint, so a raw `€` in the
                // pattern is rewritten as the three chars `â` `\u{82}` `¬` and the
                // literal silently stops matching (#7426). Every structural byte
                // tested below is ASCII, so it can never be a continuation byte.
                if bytes[i] == b'\\' {
                    out.push('\\');
                    i += 1;
                    if i < bytes.len() {
                        let ch = source[i..].chars().next().unwrap();
                        out.push(ch);
                        i += ch.len_utf8();
                    }
                } else if bytes[i] == b'[' {
                    out.push('[');
                    state = State::Regex { in_class: true };
                    i += 1;
                } else if bytes[i] == b']' {
                    out.push(']');
                    state = State::Regex { in_class: false };
                    i += 1;
                } else if bytes[i] == b'/' && !in_class {
                    out.push('/');
                    state = State::Code;
                    i += 1;
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
            State::LineComment => {
                let ch = source[i..].chars().next().unwrap();
                out.push(ch);
                if bytes[i] == b'\n' {
                    state = State::Code;
                }
                i += ch.len_utf8();
            }
            State::BlockComment => {
                if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    out.push('*');
                    out.push('/');
                    i += 2;
                    state = State::Code;
                } else {
                    let ch = source[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
        }
    }
    NormalizedSource {
        source: out,
        edit_stages: vec![edits],
    }
}

/// Describes one width-changing source edit so offsets can be mapped back to
/// the source cached for diagnostics.
#[derive(Clone, Copy, Debug)]
struct NormalizedSourceEdit {
    original_start: usize,
    original_end: usize,
    normalized_start: usize,
    normalized_end: usize,
}

struct NormalizedSource {
    source: String,
    edit_stages: Vec<Vec<NormalizedSourceEdit>>,
}

impl NormalizedSource {
    /// A pass that made no edit: the source text and no offset mapping.
    fn unchanged(source: &str) -> Self {
        Self {
            source: source.to_string(),
            edit_stages: Vec::new(),
        }
    }

    /// True when no pass edited the text, so every offset maps to itself.
    fn is_identity(&self) -> bool {
        self.edit_stages.iter().all(Vec::is_empty)
    }

    fn then(mut self, next: Self) -> Self {
        self.source = next.source;
        self.edit_stages.extend(next.edit_stages);
        self
    }

    fn original_offset(&self, normalized_offset: usize) -> usize {
        self.edit_stages
            .iter()
            .rev()
            .fold(normalized_offset, |offset, edits| {
                original_offset_for_edits(offset, edits)
            })
    }

    fn swc_span(&self, span: swc_common::Span, file_start: BytePos) -> swc_common::Span {
        if span.lo < file_start || span.hi < file_start {
            return span;
        }
        let lo = span.lo.0.saturating_sub(file_start.0) as usize;
        let hi = span.hi.0.saturating_sub(file_start.0) as usize;
        swc_common::Span::new(
            BytePos(file_start.0 + self.original_offset(lo) as u32),
            BytePos(file_start.0 + self.original_offset(hi) as u32),
        )
    }

    fn perry_span(&self, span: swc_common::Span, file_start: BytePos, file_id: FileId) -> Span {
        let span = self.swc_span(span, file_start);
        Span::new(
            file_id,
            span.lo.0.saturating_sub(1),
            span.hi.0.saturating_sub(1),
        )
    }

    fn failure(&self, error: &Error, file_start: BytePos) -> SyntaxFailure {
        SyntaxFailure {
            message: error.kind().msg().into_owned(),
            span: self.swc_span(error.span(), file_start),
        }
    }

    fn remap_module_spans(&self, module: &mut Module, file_start: BytePos) {
        if self.is_identity() {
            return;
        }
        struct RemapSpans<'a> {
            normalized: &'a NormalizedSource,
            file_start: BytePos,
        }

        impl VisitMut for RemapSpans<'_> {
            fn visit_mut_span(&mut self, span: &mut swc_common::Span) {
                *span = self.normalized.swc_span(*span, self.file_start);
            }
        }

        module.visit_mut_with(&mut RemapSpans {
            normalized: self,
            file_start,
        });
    }
}

fn original_offset_for_edits(normalized_offset: usize, edits: &[NormalizedSourceEdit]) -> usize {
    let mut cumulative_delta = 0isize;
    for edit in edits {
        if normalized_offset < edit.normalized_start {
            break;
        }
        if normalized_offset <= edit.normalized_end {
            if normalized_offset == edit.normalized_end {
                return edit.original_end;
            }
            let normalized_len = edit.normalized_end - edit.normalized_start;
            let original_len = edit.original_end - edit.original_start;
            let relative = normalized_offset - edit.normalized_start;
            return edit.original_start
                + relative.saturating_mul(original_len) / normalized_len.max(1);
        }
        cumulative_delta += (edit.normalized_end - edit.normalized_start) as isize
            - (edit.original_end - edit.original_start) as isize;
    }
    (normalized_offset as isize - cumulative_delta).max(0) as usize
}

/// Normalize two valid class grammar corners that SWC currently rejects.
/// String/comment contents are masked before tokenization, so source text that
/// merely mentions these spellings is never rewritten.
fn normalize_swc_class_syntax_with_metadata(source: &str) -> NormalizedSource {
    // Both rewrites need two specific tokens to be present: `class` followed
    // by `await`, or `static` before a method named `constructor`. Raw text
    // is a superset of the masked tokens, so a source lacking either pair of
    // words has no replacement and the masking and tokenizing can be skipped.
    let may_rewrite = (source.contains("await") && source.contains("class"))
        || (source.contains("constructor") && source.contains("static"));
    if !may_rewrite {
        return NormalizedSource::unchanged(source);
    }
    scan_swc_class_syntax(source)
}

fn scan_swc_class_syntax(source: &str) -> NormalizedSource {
    #[derive(Clone, Copy)]
    struct Token<'a> {
        start: usize,
        end: usize,
        text: &'a str,
    }

    let masked = strip_comments_and_strings(source);
    // `strip_comments_and_strings` preserves characters, not UTF-8 byte
    // widths. Map its byte boundaries back to the original source so a
    // non-ASCII comment before a class cannot skew replacement offsets.
    let mut source_boundaries = source.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
    source_boundaries.push(source.len());
    let mut masked_boundaries = masked.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
    masked_boundaries.push(masked.len());
    let mut source_offset_for_masked = vec![0usize; masked.len() + 1];
    for (masked_offset, source_offset) in masked_boundaries
        .into_iter()
        .zip(source_boundaries.into_iter())
    {
        source_offset_for_masked[masked_offset] = source_offset;
    }
    let bytes = masked.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if bytes[i].is_ascii_alphabetic() || matches!(bytes[i], b'_' | b'$') {
            i += 1;
            while bytes
                .get(i)
                .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
            {
                i += 1;
            }
        } else {
            // Advance by a whole character, never a raw byte: a non-ASCII
            // codepoint in code position (`const re = /a\u{20AC}b/;`) makes a
            // byte cursor land mid-sequence, and the `&masked[start..i]`
            // slice below then panics on a non-char-boundary index.
            i += masked[i..].chars().next().map_or(1, char::len_utf8);
        }
        tokens.push(Token {
            start,
            end: i,
            text: &masked[start..i],
        });
    }

    let mut replacements: Vec<(usize, usize, &str)> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.text == "await"
            && index > 0
            && tokens[index - 1].text == "class"
            && tokens
                .get(index + 1)
                .is_some_and(|next| matches!(next.text, "{" | "extends"))
        {
            // Script grammar permits `await` as a BindingIdentifier here, but
            // SWC tokenizes the plain spelling as the contextual keyword.
            // Escaping the leading `a` makes SWC retain the source identifier
            // value (`await`) in the AST without a post-parse visitor.
            replacements.push((
                source_offset_for_masked[token.start],
                source_offset_for_masked[token.end],
                r"\u0061wait",
            ));
            continue;
        }
        if token.text != "constructor" || tokens.get(index + 1).map(|t| t.text) != Some("(") {
            continue;
        }
        let is_static_method = match index.checked_sub(1).map(|i| tokens[i].text) {
            Some("static") => true,
            Some("async" | "get" | "set") => index >= 2 && tokens[index - 2].text == "static",
            Some("*") => {
                (index >= 2 && tokens[index - 2].text == "static")
                    || (index >= 3
                        && tokens[index - 2].text == "async"
                        && tokens[index - 3].text == "static")
            }
            _ => false,
        };
        if is_static_method {
            // A computed spelling prevents SWC from mistaking a static method
            // named `constructor` for the class's special constructor.
            replacements.push((
                source_offset_for_masked[token.start],
                source_offset_for_masked[token.end],
                "[\"constructor\"]",
            ));
        }
    }

    let mut cumulative_delta = 0isize;
    let edits = replacements
        .iter()
        .map(|(start, end, replacement)| {
            let normalized_start = (*start as isize + cumulative_delta) as usize;
            let normalized_end = normalized_start + replacement.len();
            cumulative_delta += replacement.len() as isize - (*end - *start) as isize;
            NormalizedSourceEdit {
                original_start: *start,
                original_end: *end,
                normalized_start,
                normalized_end,
            }
        })
        .collect();
    let mut result = source.to_string();
    for (start, end, replacement) in replacements.into_iter().rev() {
        result.replace_range(start..end, replacement);
    }
    NormalizedSource {
        source: result,
        edit_stages: vec![edits],
    }
}

#[cfg(test)]
fn normalize_swc_class_syntax(source: &str) -> String {
    normalize_swc_class_syntax_with_metadata(source).source
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_the_source_ends_in_is_an_error() {
        let open = [
            "{",
            "for (;;) {",
            "function f() {",
            "class A {",
            "switch (1) {",
            "try {",
            "if (1) { a(); ",
            "() => {",
        ];
        for source in open {
            for file in ["open.cjs", "open.ts"] {
                assert!(parse_typescript(source, file).is_err(), "{file}: {source}");
            }
        }
        assert!(parse_typescript("{} class A {} '{'", "closed.cjs").is_ok());
    }

    /// The gates in front of the two normalizer scans must only skip sources
    /// the scans would leave untouched: running the scan itself on each of
    /// these gated-out sources changes nothing and records no edit.
    #[test]
    fn normalizer_gates_skip_only_sources_the_scans_leave_alone() {
        let plain = [
            "",
            "(function anonymous(a,b\n) {\nreturn a+b;\n})",
            "var s = \"class await { static constructor() {} }\";",
            "// class await\nclass A { constructor() {} }",
            "class A { static x() {} constructor() {} }",
            "var o = { await: 1, class: 2 };",
            "const t = `\\u0061`; const e = \"é€\";",
        ];
        for source in plain {
            let class = normalize_swc_class_syntax_with_metadata(source);
            let scanned = scan_swc_class_syntax(source);
            assert_eq!(class.source, source);
            assert_eq!(scanned.source, source, "class gate input: {source}");
            assert!(class.is_identity());
        }
        let no_escape = [
            "",
            "var a = 1;",
            "/re/.test(\"x\"); // \\ u",
            "x = '\\x41';",
        ];
        for source in no_escape {
            let gated = normalize_unicode_identifier_escapes_with_metadata(source);
            let scanned = scan_unicode_identifier_escapes(source);
            assert_eq!(gated.source, source);
            assert_eq!(scanned.source, source, "unicode gate input: {source}");
            assert!(scanned.is_identity());
        }
        // Inputs the gates let through still rewrite.
        let class = normalize_swc_class_syntax_with_metadata("var C = class await {};");
        assert!(!class.is_identity());
        let class = normalize_swc_class_syntax_with_metadata("class A { static constructor() {} }");
        assert!(!class.is_identity());
        let esc = normalize_unicode_identifier_escapes_with_metadata("var \\u0061 = 1;");
        assert!(!esc.is_identity());
    }

    #[test]
    fn explicit_resource_management_has_no_diagnostics_for_supported_extensions() {
        let source = r#"
async function exerciseResources() {
    using syncResource = { [Symbol.dispose]() {} };
    await using asyncResource = { async [Symbol.asyncDispose]() {} };
}
export { exerciseResources };
"#;

        for filename in [
            "resources.js",
            "resources.mjs",
            "resources.ts",
            "resources.mts",
        ] {
            let mut cache = SourceCache::new();
            let result = parse_typescript_with_cache(source, filename, &mut cache)
                .unwrap_or_else(|error| panic!("{filename} failed to parse: {error:?}"));

            assert!(
                result.diagnostics.is_empty(),
                "{filename} produced diagnostics: {:?}",
                result.diagnostics
            );
        }
    }

    #[test]
    fn many_valid_using_declarations_do_not_accumulate_diagnostics() {
        let declarations = (0..70)
            .map(|index| format!("    using resource_{index} = null;\n"))
            .collect::<String>();
        let source = format!("function manyResources() {{\n{declarations}}}\n");
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(&source, "bundle.js", &mut cache).unwrap();

        assert!(
            result.diagnostics.is_empty(),
            "valid declarations produced diagnostics: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn invalid_using_declarations_still_report_diagnostics() {
        for source in ["using resource;", "using { resource } = value;"] {
            let mut cache = SourceCache::new();
            let diagnosed = match parse_typescript_with_cache(source, "invalid.js", &mut cache) {
                Ok(result) => !result.diagnostics.is_empty(),
                Err(_) => true,
            };

            assert!(
                diagnosed,
                "invalid declaration unexpectedly had no diagnostics: {source}"
            );
        }
    }

    #[test]
    fn test_es_module_detection_survives_regex_with_quote() {
        // Regression: picomatch's bundled source contains a regex literal with
        // an unescaped `"` inside a character class. Module detection must lex
        // the whole regex before looking for a trailing `export` appended by
        // the CJS wrap.
        let source = "const re = /(^[*!]|[/()[\\]{}\"])/;\nconst x = \"ok\";\nexport default x;\n";
        let module = parse_typescript(source, "vendored.js").unwrap();
        assert_eq!(module.body.len(), 3);
        assert!(matches!(
            module.body.last(),
            Some(ModuleItem::ModuleDecl(_))
        ));
    }

    #[test]
    fn test_es_module_detection_handles_template_interpolations() {
        // Regression for #9608: the old byte scanner treated a whole template
        // as an opaque string. A backtick in an interpolation regex could end
        // that fake string early and hide a trailing export. SWC's program
        // parser must classify all of these as modules.
        let cases = [
            (
                "issue repro",
                r#"const value = `${"x".replace(/[`].*$/, "")}`;
export { value };
"#,
            ),
            (
                "nested expression braces",
                r#"const value = `${({ nested: { value: "`" } }).nested.value}`;
export { value };
"#,
            ),
            (
                "nested template",
                r#"const value = `outer ${`inner ${String(/[`]/)}`}`;
export { value };
"#,
            ),
            (
                "escaped template backtick",
                r#"const value = `escaped \` ${"`"}`;
export { value };
"#,
            ),
            (
                "regex backtick and interpolation opener in character class",
                r#"const value = `${/[`${}]/.test("`")}`;
export { value };
"#,
            ),
            (
                "comment and string in interpolation",
                r#"const value = `${(() => {
    /* ` and ${ are inert here */
    return "` and ${ are inert here";
})()}`;
export { value };
"#,
            ),
            (
                "division followed by regex",
                r#"const value = `${10 / 2 + /[`]/.source.length}`;
export { value };
"#,
            ),
        ];

        for (name, source) in cases {
            let mut cache = SourceCache::new();
            let result = parse_typescript_with_cache(source, "ambiguous.js", &mut cache)
                .unwrap_or_else(|error| panic!("{name} did not parse as a module: {error:?}"));
            assert!(
                result.diagnostics.is_empty(),
                "{name} produced diagnostics: {:?}",
                result.diagnostics
            );
            assert!(matches!(
                result.module.body.last(),
                Some(ModuleItem::ModuleDecl(_))
            ));
        }
    }

    #[test]
    fn test_banner_comment_before_top_level_export_is_module() {
        // Regression for #5207: a bundler code-split chunk almost always opens
        // with a banner comment immediately followed by a top-level `export`
        // (or `import`). Module detection must look through the comment rather
        // than treating its last character as code before the module item.
        let cases = [
            "// runtime chunk (cross-chunk re-export)\nexport function rt(x) { return x; }\n",
            "// banner foo\nexport const V = 1;\n",
            "/* block banner */\nimport { x } from \"./chunk-shared.js\";\n",
            "// a\n// b\n// c\nexport { y } from \"./other.js\";\n",
        ];
        for src in cases {
            let module = parse_typescript(src, "chunk-abc.js")
                .unwrap_or_else(|e| panic!("chunk failed to parse as a module {src:?}: {e:?}"));
            assert!(matches!(
                module.body.last(),
                Some(ModuleItem::ModuleDecl(_))
            ));
        }
    }

    #[test]
    fn test_comment_does_not_create_false_module_classification() {
        // A comment ending in `;`/`{`/`}` followed by a non-keyword must leave a
        // genuine CommonJS chunk as a sloppy Script. `exportFoo`/`importMap`
        // identifiers and template contents are not module items.
        let cases = [
            "// helper;\nconst exportFoo = 1;\nwith ({}) {}\nmodule.exports = exportFoo;\n",
            "// note\nconst importMap = {};\nwith ({}) {}\nmodule.exports = importMap;\n",
            r#"const value = `${"`" + /[`${}]/.source}`;
with ({}) {}
module.exports = value;
"#,
        ];
        for source in cases {
            let mut cache = SourceCache::new();
            let result = parse_typescript_with_cache(source, "chunk.js", &mut cache)
                .unwrap_or_else(|error| panic!("CommonJS source failed to parse: {error:?}"));
            assert!(
                result.diagnostics.is_empty(),
                "CommonJS source was parsed as strict module code: {:?}",
                result.diagnostics
            );
            assert!(
                result
                    .module
                    .body
                    .iter()
                    .all(|item| matches!(item, ModuleItem::Stmt(_))),
                "CommonJS source unexpectedly contained a module declaration"
            );
        }
    }

    #[test]
    fn test_division_not_treated_as_regex() {
        // `a / b` must not be consumed as a regex literal that would swallow
        // the following string quote.
        let source = "const a = 1, b = 2;\nconst c = a / b; const s = \"x\";\nexport default c;\n";
        let module = parse_typescript(source, "math.js").unwrap();
        assert_eq!(module.body.len(), 4);
    }

    #[test]
    fn windows_verbatim_path_parses_as_typescript() {
        // Regression for #5228: on Windows, `std::fs::canonicalize` returns a
        // verbatim path prefixed with `\\?\`. The `?` must not be treated as the
        // start of an import query string, or the extension is lost and the file
        // parses as plain JavaScript — which rejects type annotations whose exact
        // shape the TS-recovery heuristic doesn't catch (`(x: Uint8Array)`).
        let cases = [
            "function f(x: Uint8Array) {}\n",
            "const f = (x: Uint8Array) => 1;\n",
            "function f(x: Uint8Array[]) {}\n",
            "const f = (chunk: Uint8Array | string) => {};\n",
        ];
        for src in cases {
            parse_typescript(src, r"\\?\C:\Users\x\repro.ts")
                .unwrap_or_else(|e| panic!("verbatim .ts path failed to parse {src:?}: {e:?}"));
        }
    }

    #[test]
    fn path_for_extension_check_strips_verbatim_prefix_and_query() {
        assert_eq!(path_for_extension_check(r"\\?\C:\a\mod.ts"), r"C:\a\mod.ts");
        assert_eq!(path_for_extension_check("./mod.ts?inline"), "./mod.ts");
        assert_eq!(path_for_extension_check("mod.wasm#section"), "mod.wasm");
        assert_eq!(path_for_extension_check("/home/u/mod.ts"), "/home/u/mod.ts");
    }

    #[test]
    fn file_is_es_module_by_format_honors_extension() {
        // #6542: an explicit ESM extension is a module by format regardless of
        // any package context, so its code is strict.
        assert!(file_is_es_module_by_format("/no/such/pkg/mod.mjs"));
        assert!(file_is_es_module_by_format("/no/such/pkg/mod.mts"));
        assert!(file_is_es_module_by_format("./mod.mjs?v=2"));
        // A CommonJS extension is never a module by format — Node treats `.cjs`/
        // `.cts` as CommonJS even under `"type":"module"`, so an ancestor
        // package context must not flip these to strict.
        assert!(!file_is_es_module_by_format("/no/such/pkg/mod.cjs"));
        assert!(!file_is_es_module_by_format("/no/such/pkg/mod.cts"));
        // An ambiguous extension with no package.json anywhere up the tree is a
        // CommonJS script (sloppy) — the format signal alone does not make it a
        // module (in-file import/export or a "use strict" directive still can,
        // but those are weighed by the caller, not here).
        assert!(!file_is_es_module_by_format(
            "/nonexistent-perry-6542-root/deep/mod.ts"
        ));
    }

    #[test]
    fn test_parse_simple_function() {
        let source = r#"
            function factorial(n: number): number {
                if (n <= 1) return 1;
                return n * factorial(n - 1);
            }
        "#;

        let module = parse_typescript(source, "test.ts").unwrap();
        assert_eq!(module.body.len(), 1);
    }

    #[test]
    fn test_parse_thread_promise_void_regression_source() {
        let source = r#"
            import { parallelFilter, parallelMap, spawn } from "perry/thread";

            async function spawnNonBlocking(): Promise<void> {
                const bgThread = spawn(() => {
                    let n = 0;
                    for (let i = 0; i < 10; i++) n++;
                    return n;
                });

                const result: number = await bgThread;
                console.log(result.toLocaleString("en-US"));
            }

            await spawnNonBlocking();
        "#;

        let module = parse_typescript(source, "thread.ts").unwrap();
        assert_eq!(module.body.len(), 3);
    }

    #[test]
    fn test_parse_thread_promise_void_windows_uppercase_ts_path() {
        let source = r#"
            async function spawnNonBlocking(): Promise<void> {
                const result: number = await Promise.resolve(1);
                console.log(result);
            }
        "#;

        let module = parse_typescript(source, r"C:\repo\src\THREAD.TS").unwrap();
        assert_eq!(module.body.len(), 1);
    }

    #[test]
    fn test_parse_thread_promise_void_extensionless_fallback() {
        let source = r#"
            async function spawnNonBlocking(): Promise<void> {
                const result: number = await Promise.resolve(1);
                console.log(result);
            }
        "#;

        let module = parse_typescript(source, "thread").unwrap();
        assert_eq!(module.body.len(), 1);
    }

    #[test]
    fn test_parse_class() {
        let source = r#"
            class Trade {
                public id: number;
                public amount: bigint;

                constructor(id: number) {
                    this.id = id;
                    this.amount = 0n;
                }
            }
        "#;

        let module = parse_typescript(source, "test.ts").unwrap();
        assert_eq!(module.body.len(), 1);
    }

    #[test]
    fn test_parse_with_cache() {
        let source = "let x: number = 42;";
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.ts", &mut cache).unwrap();

        assert_eq!(result.module.body.len(), 1);
        assert!(!result.file_id.0 == FileId::DUMMY.0);
        assert!(result.diagnostics.is_empty());

        // Verify the file is in the cache
        assert!(cache.get_file(result.file_id).is_some());
    }

    #[test]
    fn test_parse_error_with_cache() {
        let source = "let x: number = ;"; // Invalid syntax
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.ts", &mut cache);

        assert!(result.is_err());
    }

    #[test]
    fn test_parse_js_sloppy_with_without_ts_warning() {
        let source = r#"
            function foo() {
                var a = { a: 10 };
                with (a) {
                    return () => a;
                }
            }
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_js_sloppy_yield_arrow_parameter() {
        let source = r#"
            var yield = 23;
            var f = (x = yield) => x;
            var g = yield => yield;
            var h = (yield) => yield;
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_js_sloppy_future_reserved_words() {
        let source = r#"
            var implements = "implements";
            var interface = "interface";
            var package = "package";
            var private = "private";
            var protected = "protected";
            var public = "public";
            var static = "static";
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_js_lookalike_directives_keep_function_body_sloppy() {
        let source = r#"
            function doubledSpace() {
                "use  strict";
                var public = 1;
                return public;
            }
            function escapedSpace() {
                "use\x20strict";
                var yield = 2;
                return yield;
            }
            function interrupted() {
                var interface = 3;
                "use strict";
                return interface;
            }
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_js_sloppy_escaped_contextual_identifiers() {
        let source = r#"
            var imp\u006Cements = 1;
            var yie\u006Cd = 2;
            var awa\u0069t = 3;
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_js_keyword_property_accessors() {
        let source = r#"
            var obj = { await: 0, yield: 1, static: 2, implements: 3 };
            obj.await = "await";
            obj.yield = "yield";
            obj.static = "static";
            obj.implements = "implements";
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_ts_still_rejects_ts_syntax_errors() {
        let source = "let x: number = ;";
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.ts", &mut cache);

        assert!(result.is_err());
    }

    #[test]
    fn test_parse_js_module_syntax_still_uses_module_parser() {
        let source = r#"
            export const value = 1;
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_js_regex_preserves_control_unicode_escapes() {
        let source = r#"
            const ASCII_WHITESPACE_REPLACE_REGEX = /[\u0009\u000A\u000C\u000D\u0020]/g;
            export default ASCII_WHITESPACE_REPLACE_REGEX;
        "#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "undici-cjs-wrap.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_minified_js_module_syntax_uses_module_parser() {
        let source = r#"const value=1;export{value};"#;
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(source, "test.js", &mut cache).unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn test_parse_js_script_regex_preserves_control_unicode_escapes() {
        let source = r#"
'use strict'

const ASCII_WHITESPACE_REPLACE_REGEX = /[\u0009\u000A\u000C\u000D\u0020]/g // eslint-disable-line no-control-regex

if (!ASCII_WHITESPACE_REPLACE_REGEX.test(' ')) {
  throw new Error('unexpected regex result')
}
"#;
        let mut cache = SourceCache::new();

        let result =
            parse_typescript_with_cache(source, "undici-cjs-wrap-control-regex.js", &mut cache)
                .unwrap();

        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn normalize_preserves_non_ascii_in_strings_and_comments() {
        let source = "const s = \"café\"; // déjà\nconst t = `naïve`; /* año */";
        assert_eq!(normalize_unicode_identifier_escapes(source), source);
    }

    #[test]
    fn normalize_keeps_string_unicode_escapes_literal() {
        let source = r#"let \u0061 = "\u0062";"#;
        assert_eq!(
            normalize_unicode_identifier_escapes(source),
            r#"let a = "\u0062";"#
        );
    }

    #[test]
    fn normalize_valid_static_constructor_methods_for_swc() {
        let source = r#"
// André: static constructor() in a comment is untouched.
const text = "static async constructor()";
class C {
  static constructor() {}
  static async constructor() {}
  static *constructor() {}
  static async *constructor() {}
  constructor() {}
}
"#;
        let normalized = normalize_swc_class_syntax(source);
        assert!(normalized.contains("// André: static constructor() in a comment"));
        assert!(normalized.contains("\"static async constructor()\""));
        assert!(normalized.contains("static [\"constructor\"]()"));
        assert!(normalized.contains("static async [\"constructor\"]()"));
        assert!(normalized.contains("static *[\"constructor\"]()"));
        assert!(normalized.contains("static async *[\"constructor\"]()"));
        assert!(normalized.contains("\n  constructor() {}"));
        parse_typescript(&normalized, "static-constructor.js").unwrap();
    }

    #[test]
    fn normalize_await_class_expression_name_for_script_parser() {
        let normalized = normalize_swc_class_syntax("var C = class await {};");
        assert_eq!(normalized, r"var C = class \u0061wait {};");
        let module = parse_typescript("var C = class await {};", "await-name.js").unwrap();
        let swc_ecma_ast::ModuleItem::Stmt(swc_ecma_ast::Stmt::Decl(swc_ecma_ast::Decl::Var(var))) =
            &module.body[0]
        else {
            panic!("expected var declaration");
        };
        let Some(swc_ecma_ast::Expr::Class(class)) = var.decls[0].init.as_deref() else {
            panic!("expected class expression initializer");
        };
        assert_eq!(
            class.ident.as_ref().map(|ident| ident.sym.as_ref()),
            Some("await")
        );
        parse_typescript(r"var C = class \u0061wait {};", "await-name-escaped.js").unwrap();
    }

    #[test]
    fn class_syntax_normalization_preserves_following_ast_offsets() {
        for (source, filename) in [
            (
                "var C = class await {}; function afterAwait() {}",
                "await-offset.js",
            ),
            (
                "class C { static constructor() {} } function afterConstructor() {}",
                "constructor-offset.js",
            ),
        ] {
            let module = parse_typescript(source, filename).unwrap();
            let function = module
                .body
                .iter()
                .find_map(|item| match item {
                    swc_ecma_ast::ModuleItem::Stmt(swc_ecma_ast::Stmt::Decl(
                        swc_ecma_ast::Decl::Fn(function),
                    )) => Some(function),
                    _ => None,
                })
                .expect("expected trailing function declaration");
            let expected = source.find("function").unwrap() as u32 + 1;
            assert_eq!(function.function.span.lo.0, expected, "{filename}");
            assert_eq!(module.span.hi.0, source.len() as u32 + 1, "{filename}");
        }
    }

    #[test]
    fn class_syntax_normalization_preserves_following_diagnostic_offsets() {
        let source = "class C { static constructor() {} constructor() {} constructor() {} }";
        let mut cache = SourceCache::new();
        let result = parse_typescript_with_cache(source, "constructor-diagnostic.js", &mut cache)
            .expect("duplicate constructor is a recoverable parse error");
        let duplicate = result
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message.contains("only have one constructor"))
            .expect("expected duplicate-constructor diagnostic");
        assert_eq!(
            duplicate.span.start,
            source.rfind("constructor").unwrap() as u32
        );
    }

    #[test]
    fn unicode_and_class_normalization_preserve_following_ast_offsets() {
        let source = r#"const \u0061 = 0; class C { static constructor() {} } function after() {}"#;
        let module = parse_typescript(source, "composed-offset.js").unwrap();
        let function = module
            .body
            .iter()
            .find_map(|item| match item {
                swc_ecma_ast::ModuleItem::Stmt(swc_ecma_ast::Stmt::Decl(
                    swc_ecma_ast::Decl::Fn(function),
                )) => Some(function),
                _ => None,
            })
            .expect("expected trailing function declaration");

        assert_eq!(
            function.function.span.lo.0,
            source.find("function").unwrap() as u32 + 1
        );
        assert_eq!(module.span.hi.0, source.len() as u32 + 1);
    }

    #[test]
    fn unicode_and_class_normalization_preserve_diagnostic_offsets() {
        let source = r#"const \u0061 = 0; class C { static constructor() {} constructor() {} constructor() {} }"#;
        let mut cache = SourceCache::new();
        let result = parse_typescript_with_cache(source, "composed-diagnostic.js", &mut cache)
            .expect("duplicate constructor is a recoverable parse error");
        let duplicate = result
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message.contains("only have one constructor"))
            .expect("expected duplicate-constructor diagnostic");

        assert_eq!(
            duplicate.span.start,
            source.rfind("constructor").unwrap() as u32
        );
    }

    #[test]
    fn normalize_swc_class_syntax_walks_char_boundaries() {
        // The tokenizer slices `&masked[start..i]`, so its cursor must never
        // land inside a multi-byte codepoint, including on a raw non-ASCII char in
        // code position (regex literal, identifier, operand).
        for source in [
            "const re = /a\u{20AC}b/;\n",
            "const \u{e9}t\u{e9} = 1;\n",
            "const s = [\u{3bb}, \u{2603}];\n",
        ] {
            assert_eq!(normalize_swc_class_syntax(source), source);
        }
        // ...and the source/masked boundary map still lands on the right bytes
        // when non-ASCII text precedes the token being rewritten.
        let source =
            "// caf\u{e9} \u{2603}\nconst t = \"\u{20ac}\";\nclass C { static constructor() {} }\n";
        let normalized = normalize_swc_class_syntax(source);
        assert!(normalized.contains("// caf\u{e9} \u{2603}"));
        assert!(normalized.contains("\"\u{20ac}\""));
        assert!(normalized.contains("static [\"constructor\"]() {}"));
    }

    #[test]
    fn test_parse_js_inside_type_module_package_uses_module_parser() {
        let dir =
            std::env::temp_dir().join(format!("perry_parser_type_module_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("package.json"), r#"{ "type": "module" }"#).unwrap();
        let source_path = dir.join("index.js");
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(
            "const value = 1; export { value };",
            source_path.to_str().unwrap(),
            &mut cache,
        )
        .unwrap();

        assert!(result.diagnostics.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nearest_package_scope_overrides_ancestor_esm_type() {
        let dir = std::env::temp_dir().join(format!(
            "perry_parser_nearest_package_scope_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(dir.join("package.json"), r#"{ "type": "module" }"#).unwrap();
        std::fs::write(nested.join("package.json"), r#"{ "type": "commonjs" }"#).unwrap();
        let source_path = nested.join("index.js");

        assert!(!file_is_in_esm_package_context(
            source_path.to_str().unwrap()
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_js_referenced_by_import_export_metadata_uses_module_parser() {
        let dir = std::env::temp_dir().join(format!(
            "perry_parser_exports_module_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let esm_dir = dir.join("dist/esm");
        std::fs::create_dir_all(&esm_dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{
  "name": "pkg",
  "exports": {
    ".": {
      "import": {
        "default": "./dist/esm/index.js"
      }
    }
  },
  "module": "./dist/esm/index.js"
}"#,
        )
        .unwrap();
        let source_path = esm_dir.join("index.js");
        let mut cache = SourceCache::new();

        let result = parse_typescript_with_cache(
            "await Promise.resolve(1);",
            source_path.to_str().unwrap(),
            &mut cache,
        )
        .unwrap();

        assert!(result.diagnostics.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_regex_literal_keeps_raw_non_ascii_characters() {
        // #7426: the identifier-escape pre-pass stepped through regex literals a
        // BYTE at a time and widened each byte with `as char`, so the UTF-8 bytes
        // of `€` (E2 82 AC) were rewritten as three Latin-1 codepoints. SWC then
        // parsed a pattern that could never match, with no error anywhere.
        let cases = [
            "const re = /a€b/;\n",
            "const re = /[€]/;\n",
            "const re = /€/u;\n",
            "const re = /schön/i;\n",
            "const re = /Maß/;\n",
            "const re = /\\s*(\\d+)\\s+([\\d.,]+)\\s*€/;\n",
            // #8902: whitespace code points are pattern characters too. The
            // report used both literal and character-class forms of NBSP and
            // narrow NBSP; keep them raw here (the Rust escapes decode before
            // this source reaches the TypeScript parser).
            "const re = /\u{00a0}/g;\n",
            "const re = /[\u{00a0}]/g;\n",
            "const re = /\u{202f}/g;\n",
            "const re = /[\u{202f}]/g;\n",
            // A non-ASCII character immediately after a backslash (identity
            // escape) took the other corrupting arm of the same match.
            "const re = /\\€/;\n",
            // Non-ASCII inside a character class must not desynchronize the
            // in_class tracking that terminates the literal.
            "const re = /[ö-ü]+/g;\n",
        ];
        for src in cases {
            assert_eq!(
                normalize_unicode_identifier_escapes(src),
                src,
                "pre-pass corrupted a regex literal: {src:?}"
            );
        }
    }

    #[test]
    fn test_regex_literal_non_ascii_survives_to_the_ast() {
        // End-to-end through SWC: the pattern SWC reports must be the source
        // text, including Unicode whitespace that is invisible in a diff
        // (#8902).
        for expected in ["a€b", "\u{00a0}", "\u{202f}"] {
            let source = format!("const re = /{expected}/;\n");
            let module = parse_typescript(&source, "re.ts").unwrap();
            let mut seen = None;
            for item in &module.body {
                let swc_ecma_ast::ModuleItem::Stmt(swc_ecma_ast::Stmt::Decl(
                    swc_ecma_ast::Decl::Var(var),
                )) = item
                else {
                    continue;
                };
                for decl in &var.decls {
                    if let Some(init) = decl.init.as_deref() {
                        if let swc_ecma_ast::Expr::Lit(swc_ecma_ast::Lit::Regex(re)) = init {
                            seen = Some(re.exp.to_string());
                        }
                    }
                }
            }
            assert_eq!(seen.as_deref(), Some(expected));
            assert_eq!(seen.unwrap().chars().count(), expected.chars().count());
        }
    }

    #[test]
    fn test_regex_pre_pass_still_normalizes_and_terminates() {
        // The fix must not change ASCII behavior: identifier escapes outside the
        // literal are still normalized, and `/` inside a class still does not end
        // the pattern (the picomatch shape from the test above, plus non-ASCII).
        assert_eq!(
            normalize_unicode_identifier_escapes("const \\u0061 = /[/€]/;\n"),
            "const a = /[/€]/;\n"
        );
        // `\u` INSIDE the pattern stays an escape — it is a regex escape, not an
        // identifier escape, and rewriting it would change what the regex means.
        assert_eq!(
            normalize_unicode_identifier_escapes("const re = /\\u20AC/;\n"),
            "const re = /\\u20AC/;\n"
        );
    }
}
