//! A C library: the functions its entry file exports, under the names they
//! have in the source.

use std::collections::{HashMap, HashSet};

use super::body::{position, FileError, Signature, SourceFile};
use super::ir::Scalar;
use crate::error::LowerError;
use crate::ir as hir;
use crate::types::FuncId;

/// The library a program's native files are compiled to.
pub struct Library<'a> {
    /// Its entry file among the sources.
    pub entry: usize,
    /// What already has a name, such as "a function of the C library", if
    /// anything the library is linked with does.
    pub taken: &'a dyn Fn(&str) -> Option<&'static str>,
}

const C_KEYWORDS: &[&str] = &[
    "alignas",
    "alignof",
    "auto",
    "bool",
    "break",
    "case",
    "char",
    "const",
    "constexpr",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "false",
    "float",
    "for",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "nullptr",
    "register",
    "restrict",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "static_assert",
    "struct",
    "switch",
    "thread_local",
    "true",
    "typedef",
    "typeof",
    "typeof_unqual",
    "union",
    "unsigned",
    "void",
    "volatile",
    "while",
    "_Alignas",
    "_Alignof",
    "_Atomic",
    "_BitInt",
    "_Bool",
    "_Complex",
    "_Decimal128",
    "_Decimal32",
    "_Decimal64",
    "_Generic",
    "_Imaginary",
    "_Noreturn",
    "_Static_assert",
    "_Thread_local",
];

/// The keywords C++ has and C does not.
const CPP_KEYWORDS: &[&str] = &[
    "and",
    "and_eq",
    "asm",
    "bitand",
    "bitor",
    "catch",
    "char16_t",
    "char32_t",
    "char8_t",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "compl",
    "concept",
    "const_cast",
    "consteval",
    "constinit",
    "decltype",
    "delete",
    "dynamic_cast",
    "explicit",
    "export",
    "friend",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "operator",
    "or",
    "or_eq",
    "private",
    "protected",
    "public",
    "reinterpret_cast",
    "requires",
    "static_cast",
    "template",
    "this",
    "throw",
    "try",
    "typeid",
    "typename",
    "using",
    "virtual",
    "wchar_t",
    "xor",
    "xor_eq",
];

/// Why C code cannot use this name for a `what`, if it cannot. A function
/// also needs a name that nothing the library is linked with has.
pub(super) fn refusal(name: &str, library: &Library<'_>, what: &str) -> Option<String> {
    let is_c_name = name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    if !is_c_name {
        return Some(format!(
            "`{name}` is not a name in C, which has letters, digits and `_`"
        ));
    }
    let is_function = what == "function";
    let reason = if C_KEYWORDS.contains(&name) {
        "a keyword of C"
    } else if CPP_KEYWORDS.contains(&name) {
        "a keyword of C++"
    } else {
        is_function.then(|| (library.taken)(name)).flatten()?
    };
    Some(match is_function {
        true => format!("`{name}` is {reason}; export the function under another name"),
        false => format!("`{name}` is {reason}; give the {what} another name"),
    })
}

/// The exported functions of the entry file with their names in C.
pub(super) fn functions(
    sources: &[SourceFile<'_>],
    library: &Library<'_>,
) -> std::result::Result<HashMap<FuncId, String>, FileError> {
    let module = sources[library.entry].module;
    let refuse = |message: String, at: u32| {
        let error = LowerError::new(message, position(at));
        Err((library.entry, error.into()))
    };
    let mut names = HashMap::new();
    let mut used = HashSet::new();
    for (local, exported) in super::interface::exports(module) {
        let Some(function) = module.functions.iter().find(|f| f.name == local) else {
            continue;
        };
        if let Some(message) = refusal(exported, library, "function") {
            return refuse(message, function.byte_offset);
        }
        if !used.insert(exported) {
            return refuse(
                format!("two functions are exported as `{exported}`"),
                function.byte_offset,
            );
        }
        if let Some(first) = names.insert(function.id, exported.to_string()) {
            let (first, second) = match first == local {
                true => (first.as_str(), exported),
                false => (exported, first.as_str()),
            };
            return refuse(
                format!(
                    "`{first}` is exported a second time, as `{second}`; a function of a C \
                     library has one name"
                ),
                function.byte_offset,
            );
        }
    }
    if names.is_empty() {
        return refuse(
            "this file exports no function; a C library needs one".to_string(),
            module.byte_offset,
        );
    }
    Ok(names)
}

/// C code gets an array as an address and a length, which a function cannot
/// return together.
pub(super) fn check_result(function: &hir::Function, signature: &Signature) -> anyhow::Result<()> {
    if let Some(Scalar::Numbers(_) | Scalar::Structs(_)) = signature.result {
        let message = format!(
            "`{}` returns an array, which a function of a C library cannot; pass the array to \
             fill, or return an object that holds it",
            function.name
        );
        return Err(LowerError::new(message, position(function.byte_offset)).into());
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::ir::NativeModule;
    use super::super::lower_tests::hir;
    use super::super::{lower_program, native_module, FileError, SourceFile};
    use super::Library;

    /// Lowers a library whose entry file is the first one.
    pub(in crate::native_mode) fn library(
        files: &[(&str, &str)],
    ) -> Result<NativeModule, FileError> {
        let modules: Vec<crate::Module> = files
            .iter()
            .map(|(_, body)| native_module(&hir(body)))
            .collect();
        let file_of = |import: &crate::Import| {
            let name = import.source.strip_prefix("./")?;
            files.iter().position(|(file, _)| *file == name)
        };
        let sources: Vec<SourceFile> = modules
            .iter()
            .zip(files)
            .map(|(module, (file, _))| SourceFile {
                module,
                symbol: Box::new(move |name| format!("{file}:{name}")),
                imports: module.imports.iter().map(file_of).collect(),
                place: None,
            })
            .collect();
        let taken = |name: &str| (name == "malloc").then_some("a function of the C library");
        let library = Library {
            entry: 0,
            taken: &taken,
        };
        lower_program(&sources, Some(&library), 4)
    }

    fn refuses(body: &str, needle: &str) {
        let (file, error) = library(&[("a.ts", body)]).expect_err(body);
        let error = error.to_string();
        assert_eq!(file, 0);
        assert!(error.contains(needle), "{body}\nmessage: {error}");
    }

    #[test]
    fn only_the_exports_of_the_entry_file_keep_their_names() {
        let entry = "import { twice } from \"./b.ts\"
            class Item { x: u32 = 0; get(): u32 { return this.x } }
            function inside(x: u32): u32 { return twice(x) }
            export function plain(x: u32): u32 { return inside(x) }
            function local(item: Item): u32 { return item.get() }
            export { local as renamed }";
        let other = "export function twice(x: u32): u32 { return (x << 1) >>> 0 }";
        let module = library(&[("a.ts", entry), ("b.ts", other)]).expect("a library");
        let mut functions: Vec<(&str, bool, bool)> = module
            .functions
            .iter()
            .map(|f| (f.symbol.as_str(), f.is_c_function, f.is_exported))
            .collect();
        functions.sort();
        assert_eq!(
            functions,
            [
                ("a.ts:Item.constructor", false, false),
                ("a.ts:Item.get", false, false),
                ("a.ts:inside", false, false),
                ("b.ts:twice", false, false),
                ("plain", true, false),
                ("renamed", true, false),
            ]
        );
    }

    #[test]
    fn an_export_has_a_name_c_code_can_call() {
        let export = |name: &str| format!("export function {name}(): u32 {{ return 1 }}");
        refuses(&export("register"), "`register` is a keyword of C;");
        refuses(&export("template"), "`template` is a keyword of C++;");
        refuses(
            &export("malloc"),
            "`malloc` is a function of the C library;",
        );
        refuses(&export("$f"), "`$f` is not a name in C");
        refuses(&export("größe"), "is not a name in C");
        refuses(
            "function a(): u32 { return 1 }\nfunction b(): u32 { return 2 }
             export { a as same, b as same }",
            "two functions are exported as `same`",
        );
        refuses(
            &format!("{}\nexport {{ a as b }}", export("a")),
            "`a` is exported a second time, as `b`",
        );
        refuses(
            "export const LIMIT = 64\nfunction f(): u32 { return LIMIT }",
            "exports no function",
        );
        refuses(
            "export function f(n: u32): Uint32Array { return alloc(u32, n) }",
            "pass the array to fill, or return an object that holds it",
        );
        // Inside the library every name is free.
        let inside = "function register(): u32 { return 1 }
            export function f(): u32 { return register() }";
        assert!(library(&[("a.ts", inside)]).is_ok());
    }

    #[test]
    fn a_library_function_takes_arrays_and_arenas() {
        let body = "class Slot { x: u32 = 0 }
            export function f(a: Structs<Slot>, b: Arena, c: Uint8Array | null): Arena { return b }
            export function g(slot: Slot | null): Slot | null { return slot }";
        assert!(library(&[("a.ts", body)]).is_ok());
    }
}
