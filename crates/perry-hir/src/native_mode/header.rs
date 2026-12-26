//! The C header of a library: its structs, constants and functions as C
//! code sees them, and the layout Perry gives each struct for the C compiler
//! to check.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;

use super::body::{position, File, FileError, Global, Signature, SourceFile};
use super::class::Source;
use super::ir::{Scalar, Struct, Value};
use super::library::{refusal, Library};
use super::number::{Kind, Typed};
use crate::error::LowerError;
use crate::ir as hir;
use crate::types::FuncId;

/// The struct an arena is to C code, which never sees inside it.
const ARENA: &str = "perry_arena";

/// The struct a thread is to C code. No such struct exists: the address is
/// the thread as the system names it.
const THREAD: &str = "perry_thread";

/// Names the header uses itself or takes from the headers it includes.
const OWN_NAMES: &[&str] = &[
    "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t", "int64_t",
    "size_t", "offsetof", "NULL", "UINT64_C", "INT64_C",
];

/// The name of a number type in `stdint.h`, or C's own.
fn number(ty: Scalar) -> &'static str {
    match ty {
        Scalar::Bool => "bool",
        Scalar::U8 => "uint8_t",
        Scalar::U16 => "uint16_t",
        Scalar::U32 => "uint32_t",
        Scalar::U64 => "uint64_t",
        Scalar::I8 => "int8_t",
        Scalar::I16 => "int16_t",
        Scalar::I32 => "int32_t",
        Scalar::I64 => "int64_t",
        Scalar::F32 => "float",
        Scalar::F64 => "double",
        _ => unreachable!("a number type"),
    }
}

/// The name of a number type in the source, for the name of its arrays.
fn short(ty: Scalar) -> &'static str {
    match ty {
        Scalar::U8 => "u8",
        Scalar::U16 => "u16",
        Scalar::U32 => "u32",
        Scalar::U64 => "u64",
        Scalar::I8 => "i8",
        Scalar::I16 => "i16",
        Scalar::I32 => "i32",
        Scalar::I64 => "i64",
        Scalar::F32 => "f32",
        Scalar::F64 => "f64",
        _ => unreachable!("the element of a number array"),
    }
}

/// An array as the field of a struct: the address of its first element, then
/// its length.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Array {
    Numbers(&'static str, &'static str),
    Structs(u32),
}

struct Header<'a> {
    structs: &'a [Struct],
    /// The classes C code can reach, and the arrays among their fields.
    classes: BTreeSet<u32>,
    arrays: BTreeSet<Array>,
    has_arena: bool,
    has_thread: bool,
}

impl Header<'_> {
    fn class(&self, class: u32) -> &str {
        &self.structs[class as usize].name
    }

    /// The type of the first element of an array, without the `*`.
    fn element(&self, ty: Scalar) -> String {
        match ty {
            Scalar::Numbers(element) => number(*element).to_string(),
            Scalar::Structs(class) => format!("struct {}", self.class(class)),
            _ => unreachable!("an array type"),
        }
    }

    fn array(&self, ty: Scalar) -> Array {
        match ty {
            Scalar::Numbers(element) => Array::Numbers(short(*element), number(*element)),
            Scalar::Structs(class) => Array::Structs(class),
            _ => unreachable!("an array type"),
        }
    }

    fn array_name(&self, array: Array) -> String {
        match array {
            Array::Numbers(short, _) => format!("perry_array_{short}"),
            Array::Structs(class) => format!("perry_structs_{}", self.class(class)),
        }
    }

    /// A type and the name declared with it. An array takes two parameters
    /// and one field.
    fn declare(&self, ty: Scalar, name: &str, is_field: bool) -> String {
        match ty {
            Scalar::Pointer(class) => format!("struct {} *{name}", self.class(class)),
            Scalar::Arena => format!("struct {ARENA} *{name}"),
            Scalar::Thread => format!("struct {THREAD} *{name}"),
            Scalar::Numbers(_) | Scalar::Structs(_) if is_field => {
                format!("struct {} {name}", self.array_name(self.array(ty)))
            }
            Scalar::Numbers(_) | Scalar::Structs(_) => {
                format!("{} *{name}, uint32_t {name}_length", self.element(ty))
            }
            number_type => format!("{} {name}", number(number_type)),
        }
    }

    fn result(&self, ty: Option<Scalar>) -> String {
        match ty {
            None => "void ".to_string(),
            Some(Scalar::Pointer(class)) => format!("struct {} *", self.class(class)),
            Some(Scalar::Arena) => format!("struct {ARENA} *"),
            Some(Scalar::Thread) => format!("struct {THREAD} *"),
            Some(number_type) => format!("{} ", number(number_type)),
        }
    }

    /// Adds what C code reaches through a value of this type.
    fn reach(&mut self, ty: Scalar, is_field: bool) {
        let mut waiting = Vec::new();
        self.note(ty, is_field, &mut waiting);
        while let Some(class) = waiting.pop() {
            let fields = self.structs[class as usize].fields.iter();
            for ty in fields.map(|field| field.ty).collect::<Vec<_>>() {
                self.note(ty, true, &mut waiting);
            }
        }
    }

    fn note(&mut self, ty: Scalar, is_field: bool, waiting: &mut Vec<u32>) {
        match ty {
            Scalar::Arena => self.has_arena = true,
            Scalar::Thread => self.has_thread = true,
            Scalar::Pointer(class) | Scalar::Structs(class) => {
                if self.classes.insert(class) {
                    waiting.push(class);
                }
            }
            _ => {}
        }
        if is_field && matches!(ty, Scalar::Numbers(_) | Scalar::Structs(_)) {
            self.arrays.insert(self.array(ty));
        }
    }
}

/// A constant as C writes it. `declared` is the type it has in the source.
fn constant(value: &Typed, declared: Option<Scalar>) -> Option<String> {
    let negative = |digits: String| format!("(-{digits})");
    match (value.kind, &value.value) {
        (Kind::Bool, Value::Int(_, value)) => Some((*value != 0).to_string()),
        (Kind::Int(_), Value::Int(..)) => {
            let value = value.constant()?;
            let digits = value.unsigned_abs().to_string();
            // A constant declared as a fraction is one in C too, so that
            // dividing by it means the same.
            let digits = match declared {
                Some(Scalar::F64) => format!("{digits}.0"),
                Some(Scalar::F32) => format!("{digits}.0f"),
                _ => digits,
            };
            Some(if value < 0 { negative(digits) } else { digits })
        }
        (Kind::Big(_), Value::Int(..)) => {
            let value = value.constant()?;
            let is_unsigned = match declared {
                Some(Scalar::U64) => true,
                Some(Scalar::I64) => false,
                _ => value > i64::MAX as i128,
            };
            let fits = match is_unsigned {
                true => (0..=u64::MAX as i128).contains(&value),
                false => (i64::MIN as i128..=i64::MAX as i128).contains(&value),
            };
            if !fits {
                return None;
            }
            Some(if is_unsigned {
                format!("UINT64_C({value})")
            } else if value == i64::MIN as i128 {
                // C has no literal for the smallest value.
                format!("(-INT64_C({}) - 1)", i64::MAX)
            } else if value < 0 {
                negative(format!("INT64_C({})", value.unsigned_abs()))
            } else {
                format!("INT64_C({value})")
            })
        }
        (Kind::Float, Value::Float(value)) if value.is_finite() => {
            // The shortest digits that read back as the same number.
            let digits = format!("{:?}", value.abs());
            let digits = match declared {
                Some(Scalar::F32) => format!("{digits}f"),
                _ => digits,
            };
            Some(if value.is_sign_negative() {
                negative(digits)
            } else {
                digits
            })
        }
        _ => None,
    }
}

/// The header of the library: what C code includes to call it.
pub(super) fn text(
    sources: &[SourceFile<'_>],
    library: &Library<'_>,
    files: &[File<'_>],
    structs: &[Struct],
    functions: &[(usize, Source, Signature)],
    names: &HashMap<FuncId, String>,
) -> std::result::Result<String, FileError> {
    let entry = library.entry;
    let module = sources[entry].module;
    let refuse = |file: usize, message: String, at: u32| -> FileError {
        (file, LowerError::new(message, position(at)).into())
    };
    let check = |file: usize, name: &str, what: &str, at: u32| match refusal(name, library, what) {
        Some(message) => Err(refuse(file, message, at)),
        None if OWN_NAMES.contains(&name) => Err(refuse(
            file,
            format!("`{name}` is a name the header uses; give the {what} another name"),
            at,
        )),
        None => Ok(()),
    };

    let mut header = Header {
        structs,
        classes: BTreeSet::new(),
        arrays: BTreeSet::new(),
        has_arena: false,
        has_thread: false,
    };
    // Every name the header declares outside a struct, and those inside one.
    let mut used: HashSet<String> = HashSet::new();
    let mut prototypes = Vec::new();
    for (at, source, signature) in functions {
        let function = &source.function;
        let Some(name) = names.get(&function.id) else {
            continue;
        };
        if *at != entry || source.member.is_some() {
            continue;
        }
        used.insert(name.clone());
        let mut params = Vec::new();
        let mut own: HashSet<String> = HashSet::new();
        for (param, ty) in function.params.iter().zip(&signature.params) {
            check(entry, &param.name, "parameter", param.byte_offset)?;
            let is_array = matches!(ty, Scalar::Numbers(_) | Scalar::Structs(_));
            let length = is_array.then(|| format!("{}_length", param.name));
            for name in std::iter::once(param.name.clone()).chain(length) {
                if !own.insert(name.clone()) {
                    let message = format!(
                        "two parameters are `{name}` in C, where an array `a` comes with its \
                         length `a_length`; give one another name"
                    );
                    return Err(refuse(entry, message, param.byte_offset));
                }
            }
            header.reach(*ty, false);
            params.push((*ty, param.name.clone()));
        }
        if let Some(result) = signature.result {
            header.reach(result, false);
        }
        used.extend(own);
        prototypes.push((name.clone(), params, signature.result));
    }

    // The file of each class, to say where a name is.
    let mut owners = Vec::new();
    for (file, source) in sources.iter().enumerate() {
        owners.extend(source.module.classes.iter().map(|class| (file, class)));
    }
    let place = |class: u32| {
        let (file, source) = owners[class as usize];
        let first = source.fields.first().map(|field| field.byte_offset);
        (file, first.unwrap_or(sources[file].module.byte_offset))
    };
    let mut class_names: HashMap<&str, u32> = HashMap::new();
    for class in &header.classes {
        let layout = &structs[*class as usize];
        let (file, at) = place(*class);
        check(file, &layout.name, "class", at)?;
        if layout.name.starts_with("perry_") {
            let message = format!(
                "`{}` starts with `perry_`, as the names of the header itself do; give the \
                 class another name",
                layout.name
            );
            return Err(refuse(file, message, at));
        }
        if class_names.insert(&layout.name, *class).is_some() {
            let message = format!(
                "the header of the library has two classes `{}`, one of them from another \
                 file; give one another name",
                layout.name
            );
            return Err(refuse(file, message, at));
        }
        let (_, source) = owners[*class as usize];
        for (field, place) in source.fields.iter().zip(&layout.fields) {
            check(file, &place.name, "field", field.byte_offset)?;
            used.insert(place.name.clone());
        }
    }
    if !header.arrays.is_empty() {
        used.extend(["data".to_string(), "length".to_string()]);
    }

    // The constants, in the order of the file.
    let exported: HashMap<&str, &str> = super::interface::exports(module).collect();
    let mut constants = Vec::new();
    let mut defined: HashSet<&str> = HashSet::new();
    for stmt in &module.init {
        let hir::Stmt::Let {
            name,
            ty,
            mutable,
            byte_offset,
            ..
        } = stmt
        else {
            continue;
        };
        let Some(public) = exported.get(name.as_str()) else {
            continue;
        };
        let at = *byte_offset;
        if *mutable {
            let message = format!(
                "`{name}` is exported and can change, which C code would not see; export a \
                 function that returns it"
            );
            return Err(refuse(entry, message, at));
        }
        check(entry, public, "constant", at)?;
        let is_own = public.to_ascii_lowercase().starts_with("perry_");
        if is_own || (library.taken)(public).is_some() {
            let message = match is_own {
                true => format!(
                    "`{public}` starts with `perry_`, as the names of the header itself do; \
                     give the constant another name"
                ),
                false => format!(
                    "`{public}` is {}; give the constant another name",
                    (library.taken)(public).unwrap_or_default()
                ),
            };
            return Err(refuse(entry, message, at));
        }
        if used.contains(*public) || class_names.contains_key(public) || !defined.insert(public) {
            let message = format!(
                "`{public}` is a constant and another name of the header; C replaces every \
                 use of a constant's name, so give one of them another name"
            );
            return Err(refuse(entry, message, at));
        }
        let value = match files[entry].global(module, name) {
            Some(Global::Constant(value)) => constant(value, files[entry].declared(name, ty, at)),
            _ => None,
        };
        let Some(value) = value else {
            let message = format!(
                "`{public}` is not a boolean or a number of at most 64 bits, which the \
                 constants of a C library are"
            );
            return Err(refuse(entry, message, at));
        };
        constants.push((*public, value));
    }

    let mut out = String::from(
        "/* Made by Perry. Do not edit. */\n#pragma once\n\n#include <stdbool.h>\n#include \
         <stddef.h>\n#include <stdint.h>\n\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n",
    );
    let mut declared = Vec::new();
    if header.has_arena {
        declared.push(ARENA.to_string());
    }
    if header.has_thread {
        declared.push(THREAD.to_string());
    }
    declared.extend(header.classes.iter().map(|c| header.class(*c).to_string()));
    if !declared.is_empty() {
        out.push('\n');
    }
    for name in &declared {
        let _ = writeln!(out, "struct {name};");
    }
    for array in &header.arrays {
        let element = match array {
            Array::Numbers(_, number) => number.to_string(),
            Array::Structs(class) => header.element(Scalar::Structs(*class)),
        };
        let name = header.array_name(*array);
        let _ = write!(
            out,
            "\nstruct {name} {{\n    {element} *data;\n    uint32_t length;\n}};\n"
        );
    }
    // A class without fields has nothing C code could read.
    let with_fields = |class: &&u32| !structs[**class as usize].fields.is_empty();
    for class in header.classes.iter().filter(with_fields) {
        let layout = &structs[*class as usize];
        let _ = write!(out, "\nstruct {} {{\n", layout.name);
        for field in &layout.fields {
            let _ = writeln!(out, "    {};", header.declare(field.ty, &field.name, true));
        }
        out.push_str("};\n");
    }
    if !constants.is_empty() {
        out.push('\n');
    }
    for (name, value) in &constants {
        let _ = writeln!(out, "#define {name} {value}");
    }
    out.push('\n');
    for (name, params, result) in &prototypes {
        let params: Vec<String> = params
            .iter()
            .map(|(ty, name)| header.declare(*ty, name, false))
            .collect();
        let params = match params.is_empty() {
            true => "void".to_string(),
            false => params.join(", "),
        };
        let _ = writeln!(out, "{}{name}({params});", header.result(*result));
    }
    out.push_str("\n#ifdef __cplusplus\n}\n#endif\n");

    let mut checks = String::new();
    for array in &header.arrays {
        let name = header.array_name(*array);
        let _ = writeln!(checks, "PERRY_LAYOUT(sizeof(struct {name}) == 16);");
        let _ = writeln!(checks, "PERRY_LAYOUT(offsetof(struct {name}, data) == 0);");
        let _ = writeln!(
            checks,
            "PERRY_LAYOUT(offsetof(struct {name}, length) == 8);"
        );
    }
    for class in header.classes.iter().filter(with_fields) {
        let layout = &structs[*class as usize];
        let name = &layout.name;
        let _ = writeln!(
            checks,
            "PERRY_LAYOUT(sizeof(struct {name}) == {});",
            layout.size
        );
        for field in &layout.fields {
            let _ = writeln!(
                checks,
                "PERRY_LAYOUT(offsetof(struct {name}, {}) == {});",
                field.name, field.offset
            );
        }
    }
    if !checks.is_empty() {
        out.push_str(
            "\n/* Where Perry puts every field. A compiler that puts one elsewhere stops here. \
             */\n#ifdef __cplusplus\n#define PERRY_LAYOUT(what) static_assert(what, \
             #what)\n#else\n#define PERRY_LAYOUT(what) _Static_assert(what, #what)\n#endif\n",
        );
        out.push_str(&checks);
        out.push_str("#undef PERRY_LAYOUT\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::library::tests::library;

    fn header(body: &str) -> String {
        let module = library(&[("a.ts", body)]).unwrap_or_else(|(_, error)| panic!("{error}"));
        module.header.expect("a library has a header")
    }

    fn refuses(files: &[(&str, &str)], file: usize, needle: &str) {
        let (at, error) = library(files).expect_err(needle);
        let error = error.to_string();
        assert!(error.contains(needle), "message: {error}");
        assert_eq!(at, file, "{error}");
    }

    const SMALL: &str = "class Slot { key: u64 = 0n; len: u32 = 0 }
        class Item {
          x: u32 = 0; ok: boolean = false; next: Item | null = null
          slots: Structs<Slot> | null = null; bytes: Uint8Array | null = null
          get(): u32 { return this.x }
        }
        class Hidden { a: u8 = 0 }
        class Empty {}
        export const LIMIT = 64
        export const RATE: number = 2
        export const HALF = -0.5
        export const BIG: u64 = 18446744073709551615n
        export const LOW: i64 = -5n
        export const ON = true
        const inside = 3
        export function make(): Item { return new Item() }
        export function sum(values: Uint32Array, n: u32): number { return n + inside }
        export function fill(slots: Structs<Slot>, memory: Arena, e: Empty | null): void {}
        export function isOn(item: Item | null): boolean { return ON }";

    const SMALL_HEADER: &str = r#"/* Made by Perry. Do not edit. */
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

struct perry_arena;
struct Slot;
struct Item;
struct Empty;

struct perry_array_u8 {
    uint8_t *data;
    uint32_t length;
};

struct perry_structs_Slot {
    struct Slot *data;
    uint32_t length;
};

struct Slot {
    uint64_t key;
    uint32_t len;
};

struct Item {
    uint32_t x;
    bool ok;
    struct Item *next;
    struct perry_structs_Slot slots;
    struct perry_array_u8 bytes;
};

#define LIMIT 64
#define RATE 2.0
#define HALF (-0.5)
#define BIG UINT64_C(18446744073709551615)
#define LOW (-INT64_C(5))
#define ON true

struct Item *make(void);
double sum(uint32_t *values, uint32_t values_length, uint32_t n);
void fill(struct Slot *slots, uint32_t slots_length, struct perry_arena *memory, struct Empty *e);
bool isOn(struct Item *item);

#ifdef __cplusplus
}
#endif

/* Where Perry puts every field. A compiler that puts one elsewhere stops here. */
#ifdef __cplusplus
#define PERRY_LAYOUT(what) static_assert(what, #what)
#else
#define PERRY_LAYOUT(what) _Static_assert(what, #what)
#endif
PERRY_LAYOUT(sizeof(struct perry_array_u8) == 16);
PERRY_LAYOUT(offsetof(struct perry_array_u8, data) == 0);
PERRY_LAYOUT(offsetof(struct perry_array_u8, length) == 8);
PERRY_LAYOUT(sizeof(struct perry_structs_Slot) == 16);
PERRY_LAYOUT(offsetof(struct perry_structs_Slot, data) == 0);
PERRY_LAYOUT(offsetof(struct perry_structs_Slot, length) == 8);
PERRY_LAYOUT(sizeof(struct Slot) == 16);
PERRY_LAYOUT(offsetof(struct Slot, key) == 0);
PERRY_LAYOUT(offsetof(struct Slot, len) == 8);
PERRY_LAYOUT(sizeof(struct Item) == 48);
PERRY_LAYOUT(offsetof(struct Item, x) == 0);
PERRY_LAYOUT(offsetof(struct Item, ok) == 4);
PERRY_LAYOUT(offsetof(struct Item, next) == 8);
PERRY_LAYOUT(offsetof(struct Item, slots) == 16);
PERRY_LAYOUT(offsetof(struct Item, bytes) == 32);
#undef PERRY_LAYOUT
"#;

    #[test]
    fn the_header_is_this_text() {
        assert_eq!(header(SMALL), SMALL_HEADER);
        // The same input gives the same bytes.
        assert_eq!(header(SMALL), header(SMALL));
    }

    #[test]
    fn a_library_of_numbers_has_no_structs_and_no_checks() {
        let text = header("export function add(a: u32, b: u32): u32 { return a + b }");
        assert!(
            text.contains("\nuint32_t add(uint32_t a, uint32_t b);\n"),
            "{text}"
        );
        assert!(!text.contains("struct"), "{text}");
        assert!(!text.contains("PERRY_LAYOUT"), "{text}");
        assert!(text.ends_with("#ifdef __cplusplus\n}\n#endif\n"), "{text}");
    }

    #[test]
    fn a_constant_is_written_as_c_reads_it() {
        let constant = |declaration: &str| {
            let body = format!("export const X{declaration}\nexport function f(): void {{}}");
            let text = header(&body);
            let line = text.lines().find(|line| line.starts_with("#define X "));
            line.expect("the constant").to_string()
        };
        assert_eq!(constant(" = 0"), "#define X 0");
        assert_eq!(constant(" = -7"), "#define X (-7)");
        assert_eq!(constant(" = 4294967296"), "#define X 4294967296");
        assert_eq!(constant(": u8 = 200"), "#define X 200");
        assert_eq!(constant(": number = 3"), "#define X 3.0");
        assert_eq!(constant(": number = -3"), "#define X (-3.0)");
        assert_eq!(constant(" = 1e300"), "#define X 1e300");
        assert_eq!(constant(" = 0.1"), "#define X 0.1");
        assert_eq!(constant(" = false"), "#define X false");
        assert_eq!(constant(" = 5n"), "#define X INT64_C(5)");
        assert_eq!(constant(": u64 = 5n"), "#define X UINT64_C(5)");
        assert_eq!(
            constant(": i64 = -9223372036854775808n"),
            "#define X (-INT64_C(9223372036854775807) - 1)"
        );
        assert_eq!(
            constant(" = 9223372036854775808n"),
            "#define X UINT64_C(9223372036854775808)"
        );
    }

    #[test]
    fn what_c_cannot_take_is_refused() {
        let with = |rest: &str| format!("{rest}\nexport function f(): void {{}}");
        let one = |body: String, needle: &str| refuses(&[("a.ts", &body)], 0, needle);
        one(
            with("export let count: u32 = 0"),
            "`count` is exported and can change",
        );
        one(
            with("class Item { x: u32 = 0 }\nexport const NONE: Item | null = null"),
            "`NONE` is not a boolean or a number",
        );
        one(
            with("const a = 1\nexport { a as register }"),
            "`register` is a keyword of C; give the constant another name",
        );
        one(
            with("export const malloc = 1"),
            "`malloc` is a function of the C library; give the constant another name",
        );
        one(
            with("export const PERRY_X = 1"),
            "`PERRY_X` starts with `perry_`",
        );
        one(
            "export const x = 1\nexport function f(x: u32): u32 { return x }".to_string(),
            "`x` is a constant and another name of the header",
        );
        one(
            "export function f(template: u32): u32 { return template }".to_string(),
            "`template` is a keyword of C++; give the parameter another name",
        );
        one(
            "export function f(uint8_t: u32): u32 { return uint8_t }".to_string(),
            "`uint8_t` is a name the header uses; give the parameter another name",
        );
        one(
            "export function f(a: Uint8Array, a_length: u32): u32 { return a_length }".to_string(),
            "two parameters are `a_length` in C",
        );
        one(
            "class Item { int: u32 = 0 }\nexport function f(item: Item): void {}".to_string(),
            "`int` is a keyword of C; give the field another name",
        );
        one(
            "class Item { #x: u32 = 0 }\nexport function f(item: Item): void {}".to_string(),
            "`#x` is not a name in C",
        );
        one(
            "class union { x: u32 = 0 }\nexport function f(item: union): void {}".to_string(),
            "`union` is a keyword of C; give the class another name",
        );
        one(
            "class perry_item { x: u32 = 0 }\nexport function f(item: perry_item): void {}"
                .to_string(),
            "`perry_item` starts with `perry_`",
        );
        // What C code cannot reach has any name.
        let inside = "class Item { int: u32 = 0; #x: u32 = 0 }
            function g(template: Item): u32 { return template.int }
            export function f(): u32 { return g(new Item()) }";
        assert!(!header(inside).contains("Item"));
    }

    #[test]
    fn two_classes_of_one_name_cannot_share_a_header() {
        let entry = "import { Item as Other, make } from \"./b.ts\"
            class Item { x: u32 = 0 }
            export function f(item: Item): u32 { return item.x }
            export function g(): Other { return make() }";
        let other = "export class Item { y: u64 = 0n }
            export function make(): Item { return new Item() }";
        refuses(
            &[("a.ts", entry), ("b.ts", other)],
            1,
            "the header of the library has two classes `Item`",
        );
        // One of them alone is fine, also the one of the other file.
        let entry = entry.replace("export function f", "function f");
        let module = library(&[("a.ts", &entry), ("b.ts", other)]).expect("a library");
        let text = module.header.expect("a header");
        assert!(
            text.contains("struct Item {\n    uint64_t y;\n};"),
            "{text}"
        );
    }
}
