//! From the HIR of a native file to its typed form: the file, its functions
//! and their statements.

use anyhow::Result;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use swc_common::{BytePos, Span};

use super::class::{self, Members, Source};
use super::debug::Sites;
use super::expr::known;
use super::ir::{self, Callee, JumpId, Machine, NativeModule, Scalar, Value};
use super::library::Library;
use super::number::{self, Kind, Range, Typed};
use super::sum::Sums;
use super::{DeclaredVariables, is_memory_package};
use crate::ImportSpecifier;
use crate::ir as hir;
use crate::lower_bail;
use crate::types::{FuncId, LocalId, Type};

/// The one position a node keeps, as a span an error can carry.
pub(super) fn position(at: u32) -> Span {
    Span::new(BytePos(at), BytePos(at + 1))
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Signature {
    pub params: Vec<Scalar>,
    pub result: Option<Scalar>,
}

#[derive(Clone)]
pub(super) enum Global {
    Constant(Typed),
    Variable(u32, Scalar),
}

pub(super) struct File<'a> {
    typed_variables: &'a DeclaredVariables,
    pub types: HashMap<String, Scalar>,
    /// The number of its first class among those of the program.
    first_class: u32,
    /// What the memory package calls the functions this file imports from it.
    pub memory_functions: HashMap<String, String>,
    pub globals: HashMap<LocalId, Global>,
    pub functions: HashMap<FuncId, (Callee, Signature)>,
    /// Functions and constants of other native files, by the names they have here.
    pub imports: HashMap<String, (Callee, Signature)>,
    pub imported_constants: HashMap<String, Typed>,
    pub place: Option<&'a dyn Fn(u32) -> String>,
}

/// A native file of a program.
pub struct SourceFile<'a> {
    pub module: &'a hir::Module,
    /// Names a function of this file in the object file.
    pub symbol: Box<dyn Fn(&str) -> String + 'a>,
    /// For each import of the module the native file it names.
    pub imports: Vec<Option<usize>>,
    /// In a debug build: names the line of a position, for messages.
    pub place: Option<Box<dyn Fn(u32) -> String + 'a>>,
}

/// An error and the file it is in.
pub type FileError = (usize, anyhow::Error);

/// What all native files of a program share.
#[derive(Default)]
pub(super) struct Program {
    /// The value of `__platform__`.
    platform: u32,
    pub structs: Vec<ir::Struct>,
    pub members: Members,
    /// For each class: a new object is all zero bytes.
    pub starts_as_zeros: Vec<bool>,
    /// Classes whose objects' addresses become numbers, or the other way.
    pub addressed: RefCell<HashSet<u32>>,
    pub sites: RefCell<Sites>,
    /// Some function starts a thread or waits for one.
    pub has_threads: Cell<bool>,
    pub has_crc32c: Cell<bool>,
    globals: Vec<ir::Global>,
    /// The C functions the files declare, and for each parameter whether its
    /// type has `null`.
    pub externals: Vec<(ir::External, Vec<bool>)>,
}

/// The files so that each comes after those it imports, except in a cycle.
/// An import of nothing but types is erased, so it orders nothing.
fn in_import_order(sources: &[SourceFile<'_>]) -> Vec<usize> {
    fn visit(at: usize, sources: &[SourceFile<'_>], seen: &mut [bool], order: &mut Vec<usize>) {
        if std::mem::replace(&mut seen[at], true) {
            return;
        }
        let source = &sources[at];
        for (import, from) in source.module.imports.iter().zip(&source.imports) {
            if let Some(from) = *from
                && !import.type_only
                && !import.runtime_erased
            {
                visit(from, sources, seen, order);
            }
        }
        order.push(at);
    }
    let mut order = Vec::new();
    let mut seen = vec![false; sources.len()];
    for at in 0..sources.len() {
        visit(at, sources, &mut seen, &mut order);
    }
    order
}

/// Each name a file imports from another native file: the local name, the
/// file and the name of the declaration there.
fn native_imports(sources: &[SourceFile<'_>], at: usize) -> Vec<(String, usize, String)> {
    let mut names = Vec::new();
    for (import, from) in sources[at].module.imports.iter().zip(&sources[at].imports) {
        let Some(from) = *from else { continue };
        for specifier in &import.specifiers {
            let ImportSpecifier::Named { imported, local } = specifier else {
                continue;
            };
            let mut exports = super::interface::exports(sources[from].module);
            if let Some((name, _)) = exports.find(|(_, exported)| exported == imported) {
                names.push((local.clone(), from, name.to_string()));
            } else if super::interface::exports_c_function(sources[from].module, imported) {
                names.push((local.clone(), from, imported.clone()));
            }
        }
    }
    names
}

/// The files with every class they can name.
fn open_files<'a>(
    sources: &'a [SourceFile<'a>],
    imports: &[Vec<(String, usize, String)>],
    no_variables: &'a DeclaredVariables,
) -> Vec<File<'a>> {
    let mut files = Vec::new();
    let mut classes = 0;
    for source in sources {
        let mut file = File::new(source.module, no_variables, classes);
        file.place = source.place.as_deref();
        files.push(file);
        classes += source.module.classes.len() as u32;
    }
    for (at, names) in imports.iter().enumerate() {
        for (local, from, name) in names {
            if let Some(class) = files[*from].class_index(name) {
                let ty = Scalar::Pointer(class);
                files[at].types.insert(local.clone(), ty);
            }
        }
    }
    files
}

/// A type in a call from regular code.
#[derive(Debug, Clone, PartialEq)]
pub enum EntryType {
    Scalar(Scalar),
    /// An object of the class of this name in this file.
    Object {
        file: usize,
        class: String,
        nullable: bool,
    },
    /// Numbers of this type, until the function returns.
    Numbers {
        element: Scalar,
        nullable: bool,
    },
}

/// A native function that regular code can call.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub symbol: String,
    pub params: Vec<EntryType>,
    pub result: Option<EntryType>,
}

/// The functions a program's regular code can call.
pub fn entries(sources: &[SourceFile<'_>]) -> std::result::Result<Vec<Entry>, FileError> {
    let no_variables = DeclaredVariables::new();
    let imports: Vec<_> = (0..sources.len())
        .map(|at| native_imports(sources, at))
        .collect();
    let files = open_files(sources, &imports, &no_variables);
    let is_nullable = |ty: &Type| matches!(ty, Type::Union(all) if all.contains(&Type::Null));
    let entry_type = |scalar: Scalar, ty: &Type| match scalar {
        Scalar::Numbers(element) => EntryType::Numbers {
            element: *element,
            nullable: is_nullable(ty),
        },
        Scalar::Pointer(class) => {
            // Files without a class share their first number with the next.
            let file = files.iter().rposition(|file| file.first_class <= class);
            let file = file.expect("the file of the class");
            let index = (class - files[file].first_class) as usize;
            EntryType::Object {
                file,
                class: sources[file].module.classes[index].name.clone(),
                nullable: is_nullable(ty),
            }
        }
        scalar => EntryType::Scalar(scalar),
    };
    let mut entries = Vec::new();
    for (at, source) in sources.iter().enumerate() {
        let exported: HashSet<&str> = super::interface::exports(source.module)
            .map(|(local, _)| local)
            .collect();
        for function in &source.module.functions {
            if !exported.contains(function.name.as_str()) {
                continue;
            }
            let Signature { params, result } =
                files[at].signature(function).map_err(|error| (at, error))?;
            let refuse = |message: &str, position_of: u32| {
                let error = crate::error::LowerError::new(message, position(position_of));
                Err((at, error.into()))
            };
            for (scalar, param) in params.iter().zip(&function.params) {
                if matches!(scalar, Scalar::Structs(_) | Scalar::Arena | Scalar::Thread) {
                    return refuse(
                        "a regular file cannot pass this; pass an object of a native class \
                         that has it as a field",
                        param.byte_offset,
                    );
                }
            }
            if let Some(Scalar::Numbers(_) | Scalar::Structs(_) | Scalar::Arena | Scalar::Thread) =
                result
            {
                return refuse(
                    "a regular file cannot hold this; return an object of a native class \
                     that has it as a field",
                    function.byte_offset,
                );
            }
            entries.push(Entry {
                symbol: (source.symbol)(&function.name),
                params: params
                    .iter()
                    .zip(&function.params)
                    .map(|(scalar, param)| entry_type(*scalar, &param.ty))
                    .collect(),
                result: result.map(|scalar| entry_type(scalar, &function.return_type)),
            });
        }
    }
    Ok(entries)
}

/// The typed form of a program's native files, or the first thing in them
/// that has none. In a `library` only the exported functions of its entry
/// file are left for others to call. `platform` is the value of `__platform__`.
pub fn lower_program(
    sources: &[SourceFile<'_>],
    library: Option<&Library<'_>>,
    platform: u32,
) -> std::result::Result<NativeModule, FileError> {
    let no_variables = DeclaredVariables::new();
    let imports: Vec<_> = (0..sources.len())
        .map(|at| native_imports(sources, at))
        .collect();
    let mut program = Program {
        platform,
        ..Program::default()
    };
    let mut files = open_files(sources, &imports, &no_variables);
    for (at, source) in sources.iter().enumerate() {
        let structs =
            super::layout::structs(source.module, &files[at].types).map_err(|error| (at, error))?;
        program.structs.extend(structs);
        let classes = source.module.classes.iter();
        program
            .starts_as_zeros
            .extend(classes.map(class::starts_as_zeros));
    }
    for (at, source) in sources.iter().enumerate() {
        for (name, params, result) in &source.module.extern_funcs {
            let declared = files[at]
                .external(name, params, result, source.module.byte_offset)
                .map_err(|error| (at, error))?;
            let signature = Signature {
                params: declared.0.params.clone(),
                result: declared.0.result,
            };
            let target = Callee::External(program.externals.len() as u32);
            program.externals.push(declared);
            files[at].imports.insert(name.clone(), (target, signature));
        }
    }
    let import_constants = |files: &mut Vec<File<'_>>, at: usize| {
        for (local, from, name) in &imports[at] {
            if let Some(Global::Constant(value)) = files[*from].global(sources[*from].module, name)
            {
                let value = value.clone();
                files[at].imported_constants.insert(local.clone(), value);
            }
        }
    };
    for at in in_import_order(sources) {
        import_constants(&mut files, at);
        files[at]
            .lower_globals(sources[at].module, &mut program)
            .map_err(|error| (at, error))?;
    }
    let c_names = match library {
        Some(library) => Some(super::library::functions(sources, library)?),
        None => None,
    };
    let mut functions = Vec::new();
    for (at, source) in sources.iter().enumerate() {
        // In a cycle a constant can come from a file that was not done yet.
        import_constants(&mut files, at);
        for function in class::functions(source.module, files[at].first_class, &program.structs) {
            let mut signature = files[at]
                .signature(&function.function)
                .map_err(|error| (at, error))?;
            let this = function.this.map(Scalar::Pointer);
            signature.params.splice(0..0, this);
            let target = (Callee::Function(functions.len() as u32), signature.clone());
            match &function.member {
                Some(member) => drop(program.members.insert(member.clone(), target)),
                None => drop(files[at].functions.insert(function.function.id, target)),
            }
            functions.push((at, function, signature));
        }
    }
    for (at, names) in imports.iter().enumerate() {
        for (local, from, name) in names {
            let module = sources[*from].module;
            if let Some(function) = module.functions.iter().find(|f| f.name == *name) {
                let target = files[*from].functions[&function.id].clone();
                files[at].imports.insert(local.clone(), target);
            } else if module.extern_funcs.iter().any(|(own, ..)| own == name) {
                // The C function the other file declares.
                if let Some(target) = files[*from].imports.get(name).cloned() {
                    files[at].imports.insert(local.clone(), target);
                }
            } else if let Some(Global::Variable(..)) = files[*from].global(module, name) {
                let error = crate::error::LowerError::new(
                    format!(
                        "a native file cannot export `{name}`, which changes; export a \
                         function that returns it"
                    ),
                    position(module.byte_offset),
                );
                return Err((*from, error.into()));
            }
        }
    }
    let lowered = functions
        .iter()
        .map(|(at, function, signature)| {
            let symbol = (sources[*at].symbol)(&function.function.name);
            let mut lowered = lower_function(&files[*at], &program, function, signature, symbol)
                .map_err(|error| (*at, error))?;
            if let (Some(library), Some(names)) = (library, &c_names) {
                let name = names.get(&function.function.id);
                let name = name.filter(|_| *at == library.entry && function.member.is_none());
                lowered.is_exported = false;
                if let Some(name) = name {
                    super::library::check_result(&function.function, signature)
                        .map_err(|error| (*at, error))?;
                    lowered.symbol = name.clone();
                    lowered.is_c_function = true;
                }
            }
            Ok(lowered)
        })
        .collect::<std::result::Result<_, _>>()?;
    for class in program.addressed.take() {
        program.structs[class as usize].is_addressed = true;
    }
    let header = match (library, &c_names) {
        (Some(library), Some(names)) => {
            let structs = &program.structs;
            Some(super::header::text(
                sources, library, &files, structs, &functions, names,
            )?)
        }
        _ => None,
    };
    Ok(NativeModule {
        header,
        sites: (sources.iter())
            .any(|source| source.place.is_some())
            .then(|| program.sites.take().names),
        has_threads: program.has_threads.get(),
        has_crc32c: program.has_crc32c.get(),
        externals: program.externals.into_iter().map(|c| c.0).collect(),
        structs: program.structs,
        globals: program.globals,
        functions: lowered,
    })
}

/// The types and the functions a file imports from the memory package.
fn memory_package(module: &hir::Module) -> (HashMap<String, Scalar>, HashMap<String, String>) {
    let (mut types, mut functions) = (HashMap::new(), HashMap::new());
    for import in &module.imports {
        if !is_memory_package(&import.source) {
            continue;
        }
        for specifier in &import.specifiers {
            if let ImportSpecifier::Named { imported, local } = specifier {
                match Scalar::from_name(imported) {
                    Some(ty) => drop(types.insert(local.clone(), ty)),
                    // The class comes from the argument, `Structs<T>`.
                    None if imported == "Structs" => {
                        types.insert(local.clone(), Scalar::Structs(u32::MAX));
                    }
                    None => drop(functions.insert(local.clone(), imported.clone())),
                }
            }
        }
    }
    (types, functions)
}

impl<'a> File<'a> {
    pub(super) fn new(
        module: &'a hir::Module,
        no_variables: &'a DeclaredVariables,
        first_class: u32,
    ) -> Self {
        let (mut types, memory_functions) = memory_package(module);
        class::add_types(module, first_class, &mut types);
        File {
            typed_variables: module.native_mode.as_ref().unwrap_or(no_variables),
            types,
            first_class,
            memory_functions,
            globals: HashMap::new(),
            functions: HashMap::new(),
            imports: HashMap::new(),
            imported_constants: HashMap::new(),
            place: None,
        }
    }

    /// A top-level variable, by its name.
    pub(super) fn global(&self, module: &hir::Module, name: &str) -> Option<&Global> {
        module.init.iter().find_map(|stmt| match stmt {
            hir::Stmt::Let { id, name: own, .. } if own == name => self.globals.get(id),
            _ => None,
        })
    }

    fn scalar(&self, ty: &Type) -> Option<Scalar> {
        super::layout::scalar(ty, &self.types)
    }

    /// The type a variable is declared with in the source.
    pub(super) fn declared(&self, name: &str, ty: &Type, at: u32) -> Option<Scalar> {
        let is_typed = self.typed_variables.contains(&(at, name.to_string()));
        self.scalar(ty).filter(|_| is_typed)
    }

    pub(super) fn signature(&self, function: &hir::Function) -> Result<Signature> {
        let mut params = Vec::new();
        for param in &function.params {
            let Some(ty) = self.scalar(&param.ty) else {
                lower_bail!(
                    position(param.byte_offset),
                    "native code cannot take a parameter of this type yet"
                );
            };
            params.push(ty);
        }
        let mut returns_a_value = false;
        crate::tdz_check::for_each_stmt_deep(&function.body, &mut |stmt| {
            returns_a_value |= matches!(stmt, hir::Stmt::Return(Some(_), _));
        });
        let result = self.scalar(&function.return_type);
        if returns_a_value && result.is_none() {
            lower_bail!(
                position(function.byte_offset),
                "declare the type `{}` returns, such as `number` or `u32`",
                function.name
            );
        }
        Ok(Signature { params, result })
    }

    /// The C function `declare function name(params): result` names, and
    /// which of its parameters take `null`. C gets numbers, the address of an
    /// array of numbers and the address of an object.
    fn external(
        &self,
        name: &str,
        params: &[Type],
        result: &Type,
        at: u32,
    ) -> Result<(ir::External, Vec<bool>)> {
        let is_passed = |ty: Option<Scalar>| match ty {
            Some(Scalar::Structs(_) | Scalar::Arena | Scalar::Thread) | None => None,
            ty => ty,
        };
        let mut scalars = Vec::new();
        for param in params {
            let Some(ty) = is_passed(self.scalar(param)) else {
                lower_bail!(
                    position(at),
                    "`declare function {name}`: a C function takes numbers, booleans, arrays \
                     of numbers and objects of native classes"
                );
            };
            scalars.push(ty);
        }
        let result = match result {
            Type::Void => None,
            ty => match self.scalar(ty).filter(|ty| !ty.is_reference()) {
                Some(ty) => Some(ty),
                None => lower_bail!(
                    position(at),
                    "`declare function {name}`: a C function returns a number, a boolean or \
                     nothing; declare an address as `u64` and use `fromAddress`"
                ),
            },
        };
        let is_nullable = |ty: &Type| matches!(ty, Type::Union(all) if all.contains(&Type::Null));
        let function = ir::External {
            name: name.to_string(),
            params: scalars,
            result,
        };
        Ok((function, params.iter().map(is_nullable).collect()))
    }

    fn lower_globals(&mut self, module: &hir::Module, program: &mut Program) -> Result<()> {
        for stmt in &module.init {
            // It has no value of its own, or `undefined` in its place if a
            // function may run before the declaration.
            if let hir::Stmt::Let { id, name, init, .. } = stmt {
                let has_value = !matches!(init, None | Some(hir::Expr::Undefined));
                if name == super::PLATFORM && !has_value {
                    let platform = Typed::whole(program.platform as i128);
                    self.globals.insert(*id, Global::Constant(platform));
                    continue;
                }
            }
            let hir::Stmt::Let {
                id,
                name,
                ty,
                mutable,
                init: Some(init),
                byte_offset,
                ..
            } = stmt
            else {
                continue;
            };
            let declared = self.declared(name, ty, *byte_offset);
            let start = Body::new(self, program, None, *byte_offset).constant(init)?;
            if !mutable {
                self.globals.insert(*id, Global::Constant(start));
                continue;
            }
            let ty = match (declared, start.kind) {
                (Some(ty), _) => ty,
                (None, Kind::Bool) => Scalar::Bool,
                (None, Kind::Int(_) | Kind::Float) => Scalar::F64,
                (None, Kind::Object(_) | Kind::Memory(_)) => lower_bail!(
                    position(*byte_offset),
                    "declare `{name}` with a type such as `Item | null`"
                ),
                (None, Kind::Big(_)) => lower_bail!(
                    position(*byte_offset),
                    "declare `{name}` as `u64` or `i64`; a `bigint` has no fixed size"
                ),
            };
            let index = program.globals.len() as u32;
            self.globals.insert(*id, Global::Variable(index, ty));
            program.globals.push(ir::Global {
                name: name.clone(),
                ty,
                start: start.trusted(ty),
            });
        }
        Ok(())
    }
}

/// Passes after which a range that still grows takes its largest form.
const MAX_PASSES: u32 = 40;

fn lower_function(
    file: &File<'_>,
    program: &Program,
    source: &Source,
    signature: &Signature,
    symbol: String,
) -> Result<ir::Function> {
    let function = &source.function;
    let mut body = Body::new(file, program, signature.result, function.byte_offset);
    body.this = source.this;
    let own_params = signature.params.iter().skip(source.this.iter().count());
    for (param, ty) in function.params.iter().zip(own_params) {
        body.declared.insert(param.id, *ty);
        body.kinds.insert(param.id, Kind::of(*ty));
    }
    loop {
        body.start_pass();
        if source.this.is_some() {
            body.temp(Machine::Ptr);
        }
        for param in &function.params {
            body.slot(param.id);
        }
        let mut stmts = Vec::new();
        let falls_through = body.stmts(&function.body, &mut stmts)?;
        body.finish_sums()?;
        if body.has_changed {
            continue;
        }
        if falls_through && signature.result.is_some() {
            lower_bail!(
                position(function.byte_offset),
                "`{}` can end without returning a value",
                function.name
            );
        }
        return Ok(ir::Function {
            symbol,
            is_exported: function.is_exported,
            is_c_function: false,
            params: signature.params.clone(),
            result: signature.result,
            locals: body.locals,
            body: stmts,
        });
    }
}

pub(super) struct Jump {
    id: JumpId,
    labels: Vec<String>,
    pub is_loop: bool,
    /// The most rounds of a loop, if known.
    pub rounds: Option<i128>,
    /// The locals a loop sets.
    assigned: HashSet<LocalId>,
    /// Reached by a plain `break`.
    is_breakable: bool,
    has_break: bool,
    has_continue: bool,
}

type Facts = HashMap<LocalId, Range>;

/// One function on its way to the typed form. A local without a declared type
/// gets the kind that holds every value assigned to it: the body is lowered
/// again until no kind grows any more.
pub(super) struct Body<'a> {
    pub file: &'a File<'a>,
    pub program: &'a Program,
    result: Option<Scalar>,
    /// The class of `this`, which is the first local.
    pub this: Option<u32>,
    pub declared: HashMap<LocalId, Scalar>,
    pub kinds: HashMap<LocalId, Kind>,
    /// Locals set to a value a counter could not reach by itself.
    set_far: HashSet<LocalId>,
    has_changed: bool,
    pass: u32,
    /// What is known about a local at this point, beyond its kind.
    pub facts: Facts,
    slots: HashMap<LocalId, ir::LocalId>,
    locals: Vec<Machine>,
    pub jumps: Vec<Jump>,
    pub sums: Sums,
    next_jump: JumpId,
    /// The source position of the last node that had one.
    pub at: u32,
    /// Constants that are a bigint made a number, as the integer from before
    /// the rounding.
    pub whole: HashMap<LocalId, Typed>,
    /// Locals `using` can release.
    disposable: HashSet<LocalId>,
    /// What the open `using` declarations release, the last one first.
    releases: Vec<Release>,
}

struct Release {
    local: LocalId,
    /// How many jump targets were open at the declaration.
    depth: usize,
}

impl<'a> Body<'a> {
    fn new(file: &'a File<'a>, program: &'a Program, result: Option<Scalar>, at: u32) -> Self {
        Body {
            file,
            program,
            result,
            this: None,
            declared: HashMap::new(),
            kinds: HashMap::new(),
            set_far: HashSet::new(),
            has_changed: false,
            pass: 0,
            facts: Facts::new(),
            slots: HashMap::new(),
            locals: Vec::new(),
            jumps: Vec::new(),
            sums: Sums::default(),
            next_jump: 0,
            at,
            whole: HashMap::new(),
            disposable: HashSet::new(),
            releases: Vec::new(),
        }
    }

    pub(super) fn name(&self, kind: Kind) -> String {
        match kind {
            Kind::Object(Some(class)) => {
                format!("`{}`", self.program.structs[class as usize].name)
            }
            Kind::Memory(Scalar::Structs(class)) => {
                let class = &self.program.structs[class as usize].name;
                format!("`Structs<{class}>`")
            }
            Kind::Memory(Scalar::Numbers(ty)) => {
                let array = super::NUMBER_ARRAYS
                    .iter()
                    .find(|(_, element)| Scalar::from_name(element) == Some(*ty));
                format!("`{}`", array.map_or("array", |(array, _)| array))
            }
            Kind::Memory(Scalar::Thread) => "`Thread`".to_string(),
            Kind::Memory(_) => "`Arena`".to_string(),
            kind => kind.name().to_string(),
        }
    }

    fn start_pass(&mut self) {
        self.pass += 1;
        self.has_changed = false;
        self.facts.clear();
        self.whole.clear();
        self.slots.clear();
        self.locals.clear();
        self.sums.start_pass();
        self.next_jump = 0;
    }

    pub(super) fn span(&self) -> Span {
        position(self.at)
    }

    /// The value of a top-level variable, known when compiling.
    fn constant(&mut self, init: &hir::Expr) -> Result<Typed> {
        let start = self.expr(init, super::expr::Use::Exact)?;
        if matches!(start.value, Value::Int(..) | Value::Float(_) | Value::Null) {
            return Ok(start);
        }
        lower_bail!(
            self.span(),
            "a top-level variable of a native file starts with a constant value"
        )
    }

    pub(super) fn temp(&mut self, ty: Machine) -> ir::LocalId {
        self.locals.push(ty);
        self.locals.len() as ir::LocalId - 1
    }

    pub(super) fn slot(&mut self, id: LocalId) -> ir::LocalId {
        if let Some(slot) = self.slots.get(&id) {
            return *slot;
        }
        let slot = self.temp(self.kinds[&id].machine());
        self.slots.insert(id, slot);
        slot
    }

    /// Makes the kind of an undeclared local hold `kind` too.
    pub(super) fn grow(&mut self, id: LocalId, kind: Kind, is_step: bool) -> Result<Kind> {
        if let Kind::Int(range) = kind {
            let near = Range::new(-number::EXACT / 2, number::EXACT / 2);
            if !is_step && !range.is_in(near) && self.set_far.insert(id) {
                self.has_changed = true;
            }
        }
        let Some(old) = self.kinds.get(&id).copied() else {
            self.kinds.insert(id, kind);
            return Ok(kind);
        };
        let Some(mut new) = old.join(kind) else {
            lower_bail!(
                self.span(),
                "this variable holds a {} and a {}; use two variables",
                self.name(old),
                self.name(kind)
            );
        };
        if new == old {
            return Ok(old);
        }
        if self.pass > 3 {
            new = match new {
                Kind::Int(_) if self.pass > MAX_PASSES => Kind::Float,
                // A counter stays below 2^53, where no other number rounds to it.
                Kind::Int(range) if range.is_in(Range::UNIQUE) => {
                    Kind::Int(range.widen(Range::UNIQUE))
                }
                Kind::Int(range) => Kind::Int(range.widen(Range::EXACT)),
                Kind::Big(range) => Kind::Big(range.widen(Range::I64.join(Range::U64))),
                other => other,
            };
        }
        if matches!(new, Kind::Big(range) if !range.fits_64()) {
            lower_bail!(
                self.span(),
                "this variable can need more than 64 bits; declare it as `u64` or `i64`"
            );
        }
        self.kinds.insert(id, new);
        self.has_changed = true;
        Ok(new)
    }

    pub(super) fn is_counter(&self, id: LocalId) -> bool {
        !self.declared.contains_key(&id)
            && !self.set_far.contains(&id)
            && matches!(self.kinds.get(&id), Some(Kind::Int(_)))
    }

    /// Whether a local keeps its value while the innermost loop runs.
    pub(super) fn is_fixed_in_loop(&self, id: LocalId) -> bool {
        let innermost = self.jumps.iter().rev().find(|jump| jump.is_loop);
        innermost.is_some_and(|jump| !jump.assigned.contains(&id))
    }

    pub(super) fn forget(&mut self, assigned: &HashSet<LocalId>) {
        self.facts.retain(|id, _| !assigned.contains(id));
    }

    /// Keeps what holds on both paths.
    pub(super) fn join_facts(&mut self, other: &Facts) {
        self.facts.retain(|id, range| match other.get(id) {
            Some(known) => {
                *range = range.join(*known);
                true
            }
            None => false,
        });
    }

    /// Lowers statements; false when control never reaches their end.
    fn stmts(&mut self, stmts: &[hir::Stmt], out: &mut Vec<ir::Stmt>) -> Result<bool> {
        for stmt in stmts {
            if !self.stmt(stmt, Vec::new(), out)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn stmt(
        &mut self,
        stmt: &hir::Stmt,
        labels: Vec<String>,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<bool> {
        match stmt {
            hir::Stmt::Let {
                id,
                name,
                ty,
                mutable,
                init,
                byte_offset,
                ..
            } => {
                if is_part_of_using(name) {
                    return Ok(true);
                }
                self.at = *byte_offset;
                self.sums.depths.insert(*id, self.jumps.len());
                if init.as_ref().is_some_and(|init| self.is_disposable(init)) {
                    self.disposable.insert(*id);
                }
                // `a[i * n + j] += x` keeps its index in a variable of its own.
                let is_index = name.starts_with("__cmpd_key_")
                    && !self.is_debug()
                    && init.as_ref().is_some_and(|init| !self.is_big(init));
                let index = is_index.then_some(Scalar::U32);
                if let Some(ty) = index.or_else(|| self.file.declared(name, ty, *byte_offset)) {
                    self.declared.insert(*id, ty);
                    self.kinds.insert(*id, Kind::of(ty));
                }
                match init {
                    None | Some(hir::Expr::Undefined) => {
                        self.facts.remove(id);
                    }
                    Some(init) if !mutable && self.set_rounded(*id, init, out)? => {}
                    Some(init) => {
                        self.assign(*id, init, out)?;
                    }
                }
                Ok(true)
            }
            hir::Stmt::Expr(expr) => {
                self.effect(expr, out)?;
                Ok(true)
            }
            hir::Stmt::Return(value, at) => {
                self.at = *at;
                let value = match (value, self.result) {
                    (Some(value), Some(ty)) => Some(self.typed(value, ty)?),
                    (None, None) => None,
                    _ => lower_bail!(
                        self.span(),
                        "this `return` does not match the type the function returns"
                    ),
                };
                let value = match value {
                    // The value can come from memory that is released now.
                    Some(value) if !self.releases.is_empty() => {
                        let slot = self.temp(value.machine());
                        let result = ir::Value::Local(slot, value.machine());
                        out.push(ir::Stmt::Set(slot, value));
                        Some(result)
                    }
                    value => value,
                };
                self.release_from(0, out)?;
                out.push(ir::Stmt::Return(value));
                Ok(false)
            }
            hir::Stmt::If { then_branch, .. } if using_check(then_branch).is_some() => {
                let id = using_check(then_branch).expect("a declaration");
                if !self.disposable.contains(&id) {
                    lower_bail!(
                        self.span(),
                        "`using` takes what `alloc` or `arena` returns; release this with `free`"
                    );
                }
                Ok(true)
            }
            hir::Stmt::Try {
                body,
                finally: Some(finally),
                ..
            } if released(finally).is_some() => {
                let local = released(finally).expect("a declaration");
                let depth = self.jumps.len();
                self.releases.push(Release { local, depth });
                let ends = self.stmts(body, out)?;
                if ends {
                    self.release_from(self.releases.len() - 1, out)?;
                }
                self.releases.pop();
                Ok(ends)
            }
            hir::Stmt::If {
                condition: hir::Expr::Bool(true),
                then_branch,
                else_branch: None,
            } => self.block(labels, then_branch, out),
            hir::Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if !labels.is_empty() {
                    return self.block(labels, std::slice::from_ref(stmt), out);
                }
                let test = self.condition(condition)?;
                // What a constant rules out is not part of the program: a C
                // function called only there is not needed.
                if let Some(is_true) = known(&test) {
                    self.narrow(condition, is_true)?;
                    return match (is_true, else_branch) {
                        (true, _) => self.stmts(then_branch, out),
                        (false, Some(other)) => self.stmts(other, out),
                        (false, None) => Ok(true),
                    };
                }
                let before = self.facts.clone();
                self.narrow(condition, true)?;
                let mut then = Vec::new();
                let then_ends = self.stmts(then_branch, &mut then)?;
                let after_then = std::mem::replace(&mut self.facts, before);
                self.narrow(condition, false)?;
                let mut other = Vec::new();
                let other_ends =
                    self.stmts(else_branch.as_deref().unwrap_or_default(), &mut other)?;
                match (then_ends, other_ends) {
                    (true, true) => self.join_facts(&after_then),
                    (true, false) => self.facts = after_then,
                    _ => {}
                }
                out.push(ir::Stmt::If(test, then, other));
                Ok(then_ends || other_ends)
            }
            hir::Stmt::While { condition, body } => {
                self.repeat(labels, Some(condition), None, body, false, out)
            }
            hir::Stmt::DoWhile { body, condition } => {
                self.repeat(labels, Some(condition), None, body, true, out)
            }
            hir::Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    self.stmt(init, Vec::new(), out)?;
                }
                self.repeat(
                    labels,
                    condition.as_ref(),
                    update.as_ref(),
                    body,
                    false,
                    out,
                )
            }
            hir::Stmt::Labeled { label, body } => {
                let mut labels = labels;
                labels.push(label.clone());
                self.stmt(body, labels, out)
            }
            hir::Stmt::Break => self.jump(None, false, out),
            hir::Stmt::Continue => self.jump(None, true, out),
            hir::Stmt::LabeledBreak(label) => self.jump(Some(label), false, out),
            hir::Stmt::LabeledContinue(label) => self.jump(Some(label), true, out),
            hir::Stmt::Switch {
                discriminant,
                cases,
                byte_offset,
            } => {
                self.at = *byte_offset;
                self.switch(labels, discriminant, cases, out)
            }
            _ => lower_bail!(self.span(), "native code cannot do this yet"),
        }
    }

    fn open(&mut self, labels: Vec<String>, is_loop: bool, is_breakable: bool) -> JumpId {
        let id = self.next_jump;
        self.next_jump += 1;
        self.jumps.push(Jump {
            id,
            labels,
            is_loop,
            rounds: None,
            assigned: HashSet::new(),
            is_breakable,
            has_break: false,
            has_continue: false,
        });
        id
    }

    fn close(&mut self) -> Jump {
        self.jumps.pop().expect("an open statement")
    }

    fn jump(
        &mut self,
        label: Option<&String>,
        is_continue: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<bool> {
        let target = self.jumps.iter().rposition(|jump| match label {
            Some(label) => jump.labels.contains(label),
            None if is_continue => jump.is_loop,
            None => jump.is_breakable,
        });
        let Some(target) = target else {
            lower_bail!(self.span(), "this jump has no target");
        };
        let is_left = |release: &Release| release.depth > target;
        let first = self.releases.iter().position(is_left);
        self.release_from(first.unwrap_or(self.releases.len()), out)?;
        let target = &mut self.jumps[target];
        if is_continue {
            target.has_continue = true;
            out.push(ir::Stmt::Continue(target.id));
        } else {
            target.has_break = true;
            out.push(ir::Stmt::Break(target.id));
        }
        Ok(false)
    }

    /// Releases what the `using` declarations from this one on hold.
    fn release_from(&mut self, first: usize, out: &mut Vec<ir::Stmt>) -> Result<()> {
        for index in (first..self.releases.len()).rev() {
            let id = self.releases[index].local;
            let Some(kind) = self.kinds.get(&id).copied() else {
                lower_bail!(self.span(), "`using` needs a value");
            };
            let value = Value::Local(self.slot(id), kind.machine());
            let release = self.release(Typed { value, kind });
            out.push(ir::Stmt::Do(release));
        }
        Ok(())
    }

    /// Runs a statement for each 64-bit index from `from` up to `to`.
    pub(super) fn count(
        &mut self,
        from: Value,
        to: Value,
        out: &mut Vec<ir::Stmt>,
        body: impl FnOnce(Value) -> ir::Stmt,
    ) {
        let slot = self.temp(Machine::I64);
        let index = Value::Local(slot, Machine::I64);
        let next = Value::Binary {
            op: ir::BinaryOp::Add,
            ty: Machine::I64,
            nuw: true,
            nsw: true,
            left: Box::new(index.clone()),
            right: Box::new(Value::Int(Machine::I64, 1)),
        };
        out.push(ir::Stmt::Set(slot, from));
        out.push(ir::Stmt::Loop {
            id: self.next_jump,
            test: Some(number::compare(ir::Compare::SLt, index.clone(), to)),
            do_while: false,
            update: vec![ir::Stmt::Set(slot, next)],
            body: vec![body(index)],
        });
        self.next_jump += 1;
    }

    fn block(
        &mut self,
        labels: Vec<String>,
        stmts: &[hir::Stmt],
        out: &mut Vec<ir::Stmt>,
    ) -> Result<bool> {
        if labels.is_empty() {
            return self.stmts(stmts, out);
        }
        let mut after = self.facts.clone();
        let assigned = assigned_in(stmts, &[]);
        after.retain(|id, _| !assigned.contains(id));
        let id = self.open(labels, false, false);
        let mut body = Vec::new();
        let ends = self.stmts(stmts, &mut body)?;
        let has_break = self.close().has_break;
        if has_break {
            self.facts = after;
        }
        out.push(ir::Stmt::Block(id, body));
        Ok(ends || has_break)
    }

    fn repeat(
        &mut self,
        labels: Vec<String>,
        test: Option<&hir::Expr>,
        update: Option<&hir::Expr>,
        body: &[hir::Stmt],
        do_while: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<bool> {
        let test = test.filter(|test| !matches!(test, hir::Expr::Bool(true)));
        let in_body = assigned_in(body, &[]);
        let assigned = assigned_in(body, &[test, update]);
        let first_round = self.first_round(update);
        self.forget(&assigned);
        let outside = self.facts.clone();
        let id = self.open(labels, true, true);
        self.jumps.last_mut().expect("the loop").assigned = assigned;
        if let (Some((step, from)), Some(test), false) = (first_round, test, do_while)
            && !in_body.contains(&step.0)
        {
            let rounds = self.rounds(test, step, from)?;
            self.jumps.last_mut().expect("the loop").rounds = rounds;
        }
        let mut lowered_test = None;
        if let Some(test) = test.filter(|_| !do_while) {
            lowered_test = Some(self.condition(test)?);
            self.narrow(test, true)?;
        }
        let at_start = self.facts.clone();
        let mut stmts = Vec::new();
        self.stmts(body, &mut stmts)?;
        if self.jumps.last().is_some_and(|jump| jump.has_continue) {
            self.facts = at_start;
            self.forget(&in_body);
        }
        let mut updates = Vec::new();
        if let Some(update) = update {
            self.effect(update, &mut updates)?;
        }
        if let Some(test) = test.filter(|_| do_while) {
            lowered_test = Some(self.condition(test)?);
        }
        let has_break = self.close().has_break;
        self.facts = outside;
        if let Some(test) = test.filter(|_| !has_break) {
            self.narrow(test, false)?;
        }
        out.push(ir::Stmt::Loop {
            id,
            test: lowered_test,
            do_while,
            update: updates,
            body: stmts,
        });
        Ok(test.is_some() || has_break)
    }

    fn switch(
        &mut self,
        labels: Vec<String>,
        discriminant: &hir::Expr,
        cases: &[hir::SwitchCase],
        out: &mut Vec<ir::Stmt>,
    ) -> Result<bool> {
        let value = self.expr(discriminant, super::expr::Use::NoZeroSign)?;
        let value = self.keep(value, out);
        let mut assigned = HashSet::new();
        for case in cases {
            assigned.extend(assigned_in(&case.body, &[case.test.as_ref()]));
        }
        self.forget(&assigned);
        let mut tests = Vec::new();
        for (index, case) in cases.iter().enumerate() {
            if let Some(test) = &case.test {
                let test = self.expr(test, super::expr::Use::NoZeroSign)?;
                let is_equal = self.equal(value.clone(), test)?;
                tests.push((is_equal, index));
            }
        }
        let outside = self.facts.clone();
        let id = self.open(labels, false, true);
        let mut bodies = Vec::new();
        let mut ends = true;
        for case in cases {
            self.facts = outside.clone();
            let mut body = Vec::new();
            ends = self.stmts(&case.body, &mut body)?;
            bodies.push(body);
        }
        self.facts = outside;
        let has_break = self.close().has_break;
        let default = cases.iter().position(|case| case.test.is_none());
        out.push(ir::Stmt::Switch {
            id,
            tests,
            default,
            cases: bodies,
        });
        Ok(ends || has_break || default.is_none())
    }
}

/// Lowering writes `using` as a `try` statement that keeps a thrown error in
/// variables with these names. Native code throws nothing.
fn is_part_of_using(name: &str) -> bool {
    name.starts_with("__perry_pending_") || name.starts_with("__perry_has_err_")
}

/// The variable whose method of this name the first statement calls.
fn method_target(stmts: &[hir::Stmt], method: &str) -> Option<LocalId> {
    let [hir::Stmt::Expr(hir::Expr::Call { callee, .. })] = stmts else {
        return None;
    };
    match &**callee {
        hir::Expr::PropertyGet {
            object, property, ..
        } if property == method => match **object {
            hir::Expr::LocalGet(id) => Some(id),
            _ => None,
        },
        _ => None,
    }
}

fn using_check(stmts: &[hir::Stmt]) -> Option<LocalId> {
    method_target(stmts, "__perry_using_check__")
}

/// The variable the end of a `using` block releases.
fn released(finally: &[hir::Stmt]) -> Option<LocalId> {
    let [hir::Stmt::Try { body, .. }, ..] = finally else {
        return None;
    };
    let [hir::Stmt::If { then_branch, .. }] = &body[..] else {
        return None;
    };
    method_target(then_branch, "__perry_dispose__")
}

/// Every local these statements and expressions give a value.
pub(super) fn assigned_in(stmts: &[hir::Stmt], exprs: &[Option<&hir::Expr>]) -> HashSet<LocalId> {
    let mut assigned = HashSet::new();
    crate::tdz_check::for_each_stmt_deep(stmts, &mut |stmt| {
        if let hir::Stmt::Let { id, .. } = stmt {
            assigned.insert(*id);
        }
    });
    let mut visit = |expr: &hir::Expr| {
        if let hir::Expr::LocalSet(id, _) | hir::Expr::Update { id, .. } = expr {
            assigned.insert(*id);
        }
    };
    crate::tdz_check::for_each_stmts_expr(stmts, &mut visit);
    for expr in exprs.iter().flatten() {
        crate::tdz_check::for_each_expr_in(expr, &mut visit);
    }
    assigned
}
