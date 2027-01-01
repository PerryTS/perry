//! Experimental `vm.Module`, `vm.SourceTextModule` and `vm.SyntheticModule`.
//!
//! A module is an ordinary object on the prototype of its class. Its state is
//! a private record ([`slots`]) that only this file reads. Linking and
//! evaluating follow Node's `internal/vm/module`: `link` waits for whatever
//! the linker answers, and every module of the graph has its scope before the
//! first one runs, which is what lets an import cycle link.

use super::source_text::{ModuleText, Origin, What};
use super::*;
use crate::closure::{JsFunctionInfo, JsThis};
use crate::gc::{RootedSlice, RuntimeHandle};
use crate::promise::Promise;
use std::rc::Rc;

/// The fields of a module's record.
mod slots {
    pub const SYNTHETIC: u32 = 0;
    /// An index of `STATUS_NAMES`.
    pub const STATUS: u32 = 1;
    pub const IDENTIFIER: u32 = 2;
    /// The contextified object, undefined for the context of the program.
    pub const CONTEXT: u32 = 3;
    pub const SOURCE: u32 = 4;
    pub const ERROR: u32 = 5;
    pub const NAMESPACE: u32 = 6;
    /// The scope the text runs in, once the module is linked.
    pub const SCOPE: u32 = 7;
    /// The binding object of the imports: one live getter for each.
    pub const IMPORTS: u32 = 8;
    /// The linked modules, one for each request.
    pub const LINKED: u32 = 9;
    /// The exports of a synthetic module, which only `setExport` writes.
    pub const VALUES: u32 = 10;
    pub const EVALUATE: u32 = 11;
    pub const REQUESTS: u32 = 12;
    pub const SPECIFIERS: u32 = 13;
    /// The text without its imports and exports.
    pub const SCRIPT: u32 = 14;
    pub const AWAITS: u32 = 15;
    pub const COUNT: u32 = 16;
}

const UNLINKED: u8 = 0;
const LINKING: u8 = 1;
const LINKED: u8 = 2;
const EVALUATING: u8 = 3;
const EVALUATED: u8 = 4;
const ERRORED: u8 = 5;
const STATUS_NAMES: [&str; 6] = [
    "unlinked",
    "linking",
    "linked",
    "evaluating",
    "evaluated",
    "errored",
];

/// What holds the value of an export.
#[derive(Clone, Copy, PartialEq)]
enum Holder {
    /// The scope of a source text module.
    Scope,
    /// The values of a synthetic module.
    Values,
    /// The value is the namespace of the module that is the holder.
    Module,
}

impl Holder {
    fn of(kind: f64) -> Self {
        match kind as u8 {
            0 => Holder::Scope,
            1 => Holder::Values,
            _ => Holder::Module,
        }
    }
}

struct Cell {
    holder: f64,
    name: String,
    kind: Holder,
}

fn record(module: f64) -> *mut ArrayHeader {
    match object_ptr_from_value(module) {
        Some(object) => owned_state::module(object as usize),
        None => std::ptr::null_mut(),
    }
}

fn is_module(value: f64) -> bool {
    !record(value).is_null()
}

fn slot(module: f64, index: u32) -> f64 {
    crate::array::js_array_get_f64(record(module), index)
}

fn set_slot(module: f64, index: u32, value: f64) {
    crate::array::js_array_set_f64(record(module), index, value);
}

fn status(module: f64) -> u8 {
    slot(module, slots::STATUS) as u8
}

fn set_status(module: f64, status: u8) {
    set_slot(module, slots::STATUS, f64::from(status));
}

fn is_synthetic(module: f64) -> bool {
    slot(module, slots::SYNTHETIC) != 0.0
}

fn list_len(list: f64) -> u32 {
    array_ptr_from_value(list).map_or(0, |list| crate::array::js_array_length(list))
}

fn list_get(list: f64, index: u32) -> f64 {
    let list = crate::value::js_nanbox_get_pointer(list) as *const ArrayHeader;
    crate::array::js_array_get_f64(list, index)
}

fn list_push(list: &RuntimeHandle<'_>, value: f64) {
    let array = crate::value::js_nanbox_get_pointer(list.get_nanbox_f64()) as *mut ArrayHeader;
    list.set_nanbox_f64(array_value(crate::array::js_array_push_f64(array, value)));
}

fn linked_modules(module: f64) -> impl Iterator<Item = f64> {
    let linked = slot(module, slots::LINKED);
    (0..list_len(linked)).map(move |index| list_get(linked, index))
}

fn text_of(module: f64) -> ModuleText {
    let source = string_from_value(slot(module, slots::SOURCE)).expect("the text of a module");
    de::module::parse(&source).expect("the constructor parsed this text")
}

fn awaits(module: f64) -> bool {
    slot(module, slots::AWAITS) != 0.0
}

fn require_module(value: f64, class: &str) {
    if !is_module(value) {
        crate::fs::validate::throw_type_error_with_code(
            &format!("Value of \"this\" must be of type {class}"),
            "ERR_INVALID_THIS",
        );
    }
}

fn throw_not_module() -> f64 {
    crate::fs::validate::throw_error_with_code(
        "Provided module is not an instance of Module",
        "ERR_VM_MODULE_NOT_MODULE",
    )
}

fn throw_different_context() -> f64 {
    crate::fs::validate::throw_error_with_code(
        "Linked modules must use the same context",
        "ERR_VM_MODULE_DIFFERENT_CONTEXT",
    )
}

/// A native closure that holds `captures`.
fn closure(info: *const JsFunctionInfo, captures: &[&RuntimeHandle<'_>]) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, captures.len() as u32);
    for (index, value) in captures.iter().enumerate() {
        crate::closure::js_closure_set_capture_f64(closure, index as u32, value.get_nanbox_f64());
    }
    // SAFETY: the newborn closure with every capture written.
    unsafe { crate::closure::rebuild_closure_layout_and_barriers(closure, captures.len()) };
    crate::value::js_nanbox_pointer(closure as i64)
}

fn capture(closure: *const ClosureHeader, index: u32) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, index)
}

fn closure_ptr(value: f64) -> *const ClosureHeader {
    crate::value::js_nanbox_get_pointer(value) as *const ClosureHeader
}

/// `promise.then(fulfilled, rejected)`; undefined is no reaction.
fn then(promise: f64, fulfilled: f64, rejected: f64) -> f64 {
    let reaction = |value: f64| {
        if JSValue::from_bits(value.to_bits()).is_undefined() {
            std::ptr::null()
        } else {
            closure_ptr(value)
        }
    };
    promise_value(crate::promise::js_promise_then(
        crate::value::js_nanbox_get_pointer(promise) as *mut Promise,
        reaction(fulfilled),
        reaction(rejected),
    ))
}

fn promise_value(promise: *mut Promise) -> f64 {
    crate::value::js_nanbox_pointer(promise as i64)
}

/// The promise of an async function whose body is `run`.
fn settled(run: impl FnOnce() -> f64) -> f64 {
    promise_value(match crate::exception::js_call_catching(run) {
        Ok(value) => crate::promise::js_promise_resolved(value),
        Err(error) => crate::promise::js_promise_rejected(error),
    })
}

fn install_accessor(owner: &RuntimeHandle<'_>, name: &str, getter: f64, enumerable: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let getter = scope.root_nanbox_f64(getter);
    set_value_field(owner.get_nanbox_f64(), name, undefined_value());
    crate::object::set_builtin_accessor_descriptor(
        raw_addr_from_value(owner.get_nanbox_f64()),
        name.to_string(),
        crate::object::AccessorDescriptor {
            get: getter.get_nanbox_f64().to_bits(),
            set: 0,
        },
        PropertyAttrs::new(false, enumerable, true),
    );
}

macro_rules! members {
    ($($name:ident => $target:ident($($arg:ident),*);)*) => {
        $(extern "C" fn $name(_closure: *const ClosureHeader, this: JsThis $(, $arg: f64)*) -> f64 {
            $target(this.as_f64() $(, $arg)*)
        })*
    };
}

members! {
    get_status => js_vm_module_status();
    get_identifier => js_vm_module_identifier();
    get_error => js_vm_module_error();
    get_namespace => js_vm_module_namespace();
    get_context => module_context();
    get_dependency_specifiers => js_vm_source_text_module_dependency_specifiers();
    get_module_requests => js_vm_source_text_module_module_requests();
    call_link => js_vm_module_link(linker);
    call_evaluate => js_vm_module_evaluate(options);
    call_create_cached_data => js_vm_source_text_module_create_cached_data();
    call_link_requests => js_vm_source_text_module_link_requests(modules);
    call_instantiate => js_vm_source_text_module_instantiate();
    call_has_top_level_await => js_vm_source_text_module_has_top_level_await();
    call_has_async_graph => js_vm_source_text_module_has_async_graph();
    call_set_export => js_vm_synthetic_module_set_export(name, value);
}

/// Put the members of the three classes on their prototypes, once, and link
/// the two that a program constructs to `Module`.
pub(crate) fn install_module_prototypes() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let class = |name: &str| {
        scope.root_nanbox_f64(
            crate::object::native_module::bound_native_callable_export_value("vm", name),
        )
    };
    let prototype = |class: &RuntimeHandle<'_>| {
        let value =
            crate::object::ordinary_function_prototype_value_for_read(class.get_nanbox_f64());
        scope.root_nanbox_f64(value.unwrap_or_else(undefined_value))
    };
    let base = class("Module");
    let base_prototype = prototype(&base);
    let key = string_value("link");
    let Some(object) = object_ptr_from_value(base_prototype.get_nanbox_f64()) else {
        return;
    };
    let installed = crate::object::js_object_has_own(object_value(object), key);
    if JSValue::from_bits(installed.to_bits()).as_bool() {
        return;
    }
    let accessor = |owner: &RuntimeHandle<'_>, name: &str, info: *const JsFunctionInfo| {
        install_accessor(owner, name, closure(info, &[]), false);
    };
    let method = |owner: &RuntimeHandle<'_>, name: &str, info: *const JsFunctionInfo, length| {
        if let Some(owner) = object_ptr_from_value(owner.get_nanbox_f64()) {
            install_script_method(owner, name, info, length);
        }
    };
    use crate::fn_info;
    accessor(
        &base_prototype,
        "identifier",
        fn_info!(get_identifier, 0; with_declared(0)),
    );
    accessor(
        &base_prototype,
        "context",
        fn_info!(get_context, 0; with_declared(0)),
    );
    accessor(
        &base_prototype,
        "namespace",
        fn_info!(get_namespace, 0; with_declared(0)),
    );
    accessor(
        &base_prototype,
        "status",
        fn_info!(get_status, 0; with_declared(0)),
    );
    accessor(
        &base_prototype,
        "error",
        fn_info!(get_error, 0; with_declared(0)),
    );
    let link = fn_info!(call_link, 1; with_declared(1));
    method(&base_prototype, "link", link, 1);
    method(
        &base_prototype,
        "evaluate",
        fn_info!(call_evaluate, 1; with_declared(1)),
        0,
    );

    let source = class("SourceTextModule");
    let prototype_of_source = prototype(&source);
    let owner = &prototype_of_source;
    method(
        owner,
        "linkRequests",
        fn_info!(call_link_requests, 1; with_declared(1)),
        1,
    );
    method(
        owner,
        "instantiate",
        fn_info!(call_instantiate, 0; with_declared(0)),
        0,
    );
    let info = fn_info!(get_dependency_specifiers, 0; with_declared(0));
    accessor(owner, "dependencySpecifiers", info);
    accessor(
        owner,
        "moduleRequests",
        fn_info!(get_module_requests, 0; with_declared(0)),
    );
    let info = fn_info!(call_has_async_graph, 0; with_declared(0));
    method(owner, "hasAsyncGraph", info, 0);
    let info = fn_info!(call_has_top_level_await, 0; with_declared(0));
    method(owner, "hasTopLevelAwait", info, 0);
    let info = fn_info!(call_create_cached_data, 0; with_declared(0));
    method(owner, "createCachedData", info, 0);

    let synthetic = class("SyntheticModule");
    let prototype_of_synthetic = prototype(&synthetic);
    let owner = &prototype_of_synthetic;
    method(owner, "link", link, 0);
    method(
        owner,
        "setExport",
        fn_info!(call_set_export, 2; with_declared(2)),
        2,
    );

    for (class, prototype) in [
        (&source, &prototype_of_source),
        (&synthetic, &prototype_of_synthetic),
    ] {
        crate::object::prototype_chain::object_set_static_prototype(
            raw_addr_from_value(prototype.get_nanbox_f64()),
            base_prototype.get_nanbox_f64().to_bits(),
        );
        crate::closure::closure_set_static_prototype(
            raw_addr_from_value(class.get_nanbox_f64()),
            base.get_nanbox_f64().to_bits(),
        );
    }
}

fn new_module(class: &str, context: &RuntimeHandle<'_>, identifier: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let identifier = scope.root_nanbox_f64(string_value(identifier));
    let record = crate::array::js_array_alloc_with_length(slots::COUNT);
    for index in 0..slots::COUNT {
        crate::array::js_array_set_f64(record, index, undefined_value());
    }
    crate::array::js_array_set_f64(record, slots::SYNTHETIC, 0.0);
    crate::array::js_array_set_f64(record, slots::STATUS, f64::from(UNLINKED));
    crate::array::js_array_set_f64(record, slots::IDENTIFIER, identifier.get_nanbox_f64());
    crate::array::js_array_set_f64(record, slots::CONTEXT, context.get_nanbox_f64());
    let record = scope.root_nanbox_f64(array_value(record));
    let module = scope.root_nanbox_f64(object_value(crate::object::js_object_alloc(0, 0)));
    owned_state::set_module(
        raw_addr_from_value(module.get_nanbox_f64()),
        record.get_nanbox_f64(),
    );
    crate::object::brand_vm_instance(module.get_nanbox_f64(), class)
}

/// The namespace that has `cells` as its exports: each reads its holder when
/// the program reads it.
fn new_namespace(mut cells: Vec<(String, Cell)>) -> f64 {
    crate::cold_sort::sort_by(&mut cells, |(a, _), (b, _)| a.cmp(b));
    let scope = crate::gc::RuntimeHandleScope::new();
    let holders: RootedSlice<'_> = cells
        .iter()
        .map(|(_, cell)| scope.root_nanbox_f64(cell.holder))
        .collect();
    // A new getter has no other name than its place in this list.
    let getters: RootedSlice<'_> = cells
        .iter()
        .zip(&holders)
        .map(|((_, cell), holder)| scope.root_nanbox_f64(cell_getter(cell, holder)))
        .collect();
    let names: Vec<*const u8> = cells.iter().map(|(name, _)| name.as_ptr()).collect();
    let lengths: Vec<i32> = cells.iter().map(|(name, _)| name.len() as i32).collect();
    let getters: Vec<f64> = getters.iter().map(RuntimeHandle::get_nanbox_f64).collect();
    crate::object::js_create_namespace(
        cells.len() as i32,
        names.as_ptr(),
        lengths.as_ptr(),
        getters.as_ptr(),
        vec![1u8; cells.len()].as_ptr(),
    )
}

/// The getter of the binding `cell`, whose holder is `holder`.
fn cell_getter(cell: &Cell, holder: &RuntimeHandle<'_>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let name = scope.root_nanbox_f64(string_value(&cell.name));
    let kind = scope.root_nanbox_f64(f64::from(cell.kind as u8));
    closure(
        crate::fn_info!(read_cell, 0; with_declared(0)),
        &[holder, &name, &kind],
    )
}

pub extern "C" fn js_vm_module_call() -> f64 {
    throw_type_error_no_code("Class constructor Module cannot be invoked without 'new'")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_vm_module_constructor_error() -> f64 {
    throw_type_error_no_code("Module is not a constructor")
}

/// `{ attributes }` as the linker and `moduleRequests` show them.
fn attributes_value(attributes: &[(String, String)]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = crate::object::js_object_alloc_null_proto(0, attributes.len() as u32);
    let object = scope.root_nanbox_f64(object_value(object));
    for (key, value) in attributes {
        let value = string_value(value);
        set_value_field(object.get_nanbox_f64(), key, value);
    }
    object.get_nanbox_f64()
}

fn frozen(list: &RuntimeHandle<'_>) -> f64 {
    crate::object::js_object_freeze(list.get_nanbox_f64())
}

/// The frozen `moduleRequests` and `dependencySpecifiers` of a module.
fn set_requests(module: &RuntimeHandle<'_>, text: &ModuleText) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = || scope.root_nanbox_f64(array_value(crate::array::js_array_alloc(0)));
    let (requests, specifiers) = (list(), list());
    for request in &text.requests {
        let entry = crate::object::js_object_alloc_null_proto(0, 3);
        let entry = scope.root_nanbox_f64(object_value(entry));
        let specifier = scope.root_nanbox_f64(string_value(&request.specifier));
        list_push(&specifiers, specifier.get_nanbox_f64());
        let set = |name: &str, value: f64| set_value_field(entry.get_nanbox_f64(), name, value);
        set("specifier", specifier.get_nanbox_f64());
        set("attributes", attributes_value(&request.attributes));
        set("phase", string_value("evaluation"));
        list_push(&requests, frozen(&entry));
    }
    let requests = frozen(&requests);
    set_slot(module.get_nanbox_f64(), slots::REQUESTS, requests);
    let specifiers = frozen(&specifiers);
    set_slot(module.get_nanbox_f64(), slots::SPECIFIERS, specifiers);
}

pub extern "C" fn js_vm_source_text_module_new(code: f64, options: f64) -> f64 {
    if !vm_modules_enabled() {
        return throw_vm_unimplemented("SourceTextModule experimental gate", "3132");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let source = code_string_required(code, "code");
    let text = match de::module::parse(&source) {
        Ok(text) => text,
        Err(message) => throw_syntax(&message),
    };
    let (context, identifier) = module_options(options.get_nanbox_f64());
    let context = scope.root_nanbox_f64(context);
    let hash = source_hash(CACHE_KIND_MODULE, &source, &[]);
    if let Some(bytes) = validate_cached_data_option(options.get_nanbox_f64())
        && !cache_bytes_accepted(&bytes, CACHE_KIND_MODULE, hash)
    {
        return throw_vm_module_cached_data_rejected();
    }
    let module = scope.root_nanbox_f64(new_module("SourceTextModule", &context, &identifier));
    let source = string_value(&source);
    set_slot(module.get_nanbox_f64(), slots::SOURCE, source);
    let script = string_value(&text.script);
    set_slot(module.get_nanbox_f64(), slots::SCRIPT, script);
    let awaits = f64::from(u8::from(text.has_top_level_await));
    set_slot(module.get_nanbox_f64(), slots::AWAITS, awaits);
    set_requests(&module, &text);
    if text.requests.is_empty() {
        let linked = array_value(crate::array::js_array_alloc(0));
        set_slot(module.get_nanbox_f64(), slots::LINKED, linked);
    }
    module.get_nanbox_f64()
}

pub extern "C" fn js_vm_synthetic_module_new(
    export_names_value: f64,
    evaluate_callback: f64,
    options: f64,
) -> f64 {
    if !vm_modules_enabled() {
        return throw_vm_unimplemented("SyntheticModule experimental gate", "3133");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let export_names = scope.root_nanbox_f64(export_names_value);
    let evaluate_callback = scope.root_nanbox_f64(evaluate_callback);
    let options = scope.root_nanbox_f64(options);
    let names: Option<Vec<String>> =
        array_ptr_from_value(export_names.get_nanbox_f64()).and_then(|_| {
            let len = list_len(export_names.get_nanbox_f64());
            (0..len)
                .map(|index| string_from_value(list_get(export_names.get_nanbox_f64(), index)))
                .collect()
        });
    let Some(names) = names else {
        let message = format!(
            "The \"exportNames\" argument must be an Array of unique strings. Received {}",
            crate::fs::validate::describe_received(export_names.get_nanbox_f64())
        );
        throw_invalid_arg(&message);
    };
    for (index, name) in names.iter().enumerate() {
        if names[index + 1..].contains(name) {
            throw_invalid_arg_value(&format!(
                "The property 'exportNames.{name}' is duplicated. Received '{name}'"
            ));
        }
    }
    crate::fs::validate::validate_function("evaluateCallback", evaluate_callback.get_nanbox_f64());
    let (context, identifier) = module_options(options.get_nanbox_f64());
    let context = scope.root_nanbox_f64(context);
    let module = scope.root_nanbox_f64(new_module("SyntheticModule", &context, &identifier));
    set_slot(module.get_nanbox_f64(), slots::SYNTHETIC, 1.0);
    let values = crate::object::js_object_alloc_null_proto(0, names.len() as u32);
    let values = scope.root_nanbox_f64(object_value(values));
    for name in &names {
        set_value_field(values.get_nanbox_f64(), name, undefined_value());
    }
    set_slot(
        module.get_nanbox_f64(),
        slots::VALUES,
        values.get_nanbox_f64(),
    );
    let cells = names.into_iter().map(|name| {
        let cell = Cell {
            holder: values.get_nanbox_f64(),
            name: name.clone(),
            kind: Holder::Values,
        };
        (name, cell)
    });
    let namespace = new_namespace(cells.collect());
    set_slot(module.get_nanbox_f64(), slots::NAMESPACE, namespace);
    set_slot(
        module.get_nanbox_f64(),
        slots::EVALUATE,
        evaluate_callback.get_nanbox_f64(),
    );
    set_status(module.get_nanbox_f64(), LINKED);
    module.get_nanbox_f64()
}

pub extern "C" fn js_vm_module_status(module: f64) -> f64 {
    require_module(module, "Module");
    string_value(STATUS_NAMES[usize::from(status(module))])
}

pub extern "C" fn js_vm_module_identifier(module: f64) -> f64 {
    require_module(module, "Module");
    slot(module, slots::IDENTIFIER)
}

fn module_context(module: f64) -> f64 {
    require_module(module, "Module");
    slot(module, slots::CONTEXT)
}

pub extern "C" fn js_vm_module_error(module: f64) -> f64 {
    require_module(module, "Module");
    if status(module) != ERRORED {
        return throw_vm_status("Module status must be errored");
    }
    slot(module, slots::ERROR)
}

pub extern "C" fn js_vm_module_namespace(module: f64) -> f64 {
    require_module(module, "Module");
    let namespace = slot(module, slots::NAMESPACE);
    if status(module) < LINKED || JSValue::from_bits(namespace.to_bits()).is_undefined() {
        return throw_vm_status("Module status must not be unlinked or linking");
    }
    namespace
}

// ── linking ────────────────────────────────────────────────────────────────

pub extern "C" fn js_vm_module_link(module: f64, linker: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let module = scope.root_nanbox_f64(module);
    let linker = scope.root_nanbox_f64(linker);
    if is_module(module.get_nanbox_f64()) && is_synthetic(module.get_nanbox_f64()) {
        return undefined_value();
    }
    settled(|| {
        require_module(module.get_nanbox_f64(), "Module");
        crate::fs::validate::validate_function("linker", linker.get_nanbox_f64());
        match status(module.get_nanbox_f64()) {
            UNLINKED => {}
            LINKED => {
                crate::fs::validate::throw_error_with_code(
                    "Module has already been linked",
                    "ERR_VM_MODULE_ALREADY_LINKED",
                );
            }
            _ => return throw_vm_status("Module status must be unlinked"),
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let linked = scope.root_nanbox_f64(link_requests_of(&module, &linker));
        let instantiated = closure(
            crate::fn_info!(graph_linked, 1; with_declared(1)),
            &[&module],
        );
        then(linked.get_nanbox_f64(), instantiated, undefined_value())
    })
}

/// Ask the linker for every request of `module`; the promise settles when each
/// answer is a module whose own requests are linked.
fn link_requests_of(module: &RuntimeHandle<'_>, linker: &RuntimeHandle<'_>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    // Also what a linker that throws leaves behind, as in Node.
    set_status(module.get_nanbox_f64(), LINKING);
    let answers = scope.root_nanbox_f64(array_value(crate::array::js_array_alloc(0)));
    for index in 0..list_len(slot(module.get_nanbox_f64(), slots::REQUESTS)) {
        let field = |name: &str| {
            let request = list_get(slot(module.get_nanbox_f64(), slots::REQUESTS), index);
            object_ptr_from_value(request)
                .map_or_else(undefined_value, |from| get_field(from, name))
        };
        let specifier = scope.root_nanbox_f64(field("specifier"));
        let attributes = scope.root_nanbox_f64(field("attributes"));
        let extra = scope.root_nanbox_f64(object_value(crate::object::js_object_alloc(0, 2)));
        for name in ["attributes", "assert"] {
            set_value_field(extra.get_nanbox_f64(), name, attributes.get_nanbox_f64());
        }
        let args = [
            specifier.get_nanbox_f64(),
            module.get_nanbox_f64(),
            extra.get_nanbox_f64(),
        ];
        // SAFETY: the callable that `link` checked, and as many arguments as
        // `args` has.
        let answer = unsafe {
            crate::closure::js_native_call_value(
                linker.get_nanbox_f64(),
                crate::closure::plain_call_receiver(),
                args.as_ptr(),
                args.len(),
            )
        };
        let answer =
            scope.root_nanbox_f64(promise_value(crate::promise::js_promise_resolved(answer)));
        let check = closure(
            crate::fn_info!(request_answered, 1; with_declared(1)),
            &[module, linker, &specifier],
        );
        let answer = then(answer.get_nanbox_f64(), check, undefined_value());
        list_push(&answers, answer);
    }
    let answers = crate::value::js_nanbox_get_pointer(answers.get_nanbox_f64());
    let all = crate::promise::js_promise_all(answers as *const ArrayHeader);
    let all = scope.root_nanbox_f64(promise_value(all));
    let done = scope.root_nanbox_f64(closure(
        crate::fn_info!(requests_answered, 1; with_declared(1)),
        &[module],
    ));
    let failed = closure(
        crate::fn_info!(request_failed, 1; with_declared(1)),
        &[module],
    );
    then(all.get_nanbox_f64(), done.get_nanbox_f64(), failed)
}

/// Captures: the module, the linker, the specifier.
extern "C" fn request_answered(closed: *const ClosureHeader, _this: JsThis, answer: f64) -> f64 {
    if !is_module(answer) {
        return throw_not_module();
    }
    let module = capture(closed, 0);
    if slot(answer, slots::CONTEXT).to_bits() != slot(module, slots::CONTEXT).to_bits() {
        return throw_different_context();
    }
    match status(answer) {
        ERRORED => throw_link_failure(
            &string_from_value(capture(closed, 2)).unwrap_or_default(),
            "resolved to an errored module",
        ),
        UNLINKED => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let answer = scope.root_nanbox_f64(answer);
            let linker = scope.root_nanbox_f64(capture(closed, 1));
            let linked = scope.root_nanbox_f64(link_requests_of(&answer, &linker));
            let give = closure(
                crate::fn_info!(give_captured, 1; with_declared(1)),
                &[&answer],
            );
            then(linked.get_nanbox_f64(), give, undefined_value())
        }
        _ => answer,
    }
}

fn throw_link_failure(specifier: &str, why: &str) -> f64 {
    crate::fs::validate::throw_error_with_code(
        &format!("request for '{specifier}' {why}"),
        "ERR_VM_MODULE_LINK_FAILURE",
    )
}

extern "C" fn give_captured(closed: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    capture(closed, 0)
}

extern "C" fn requests_answered(closed: *const ClosureHeader, _this: JsThis, modules: f64) -> f64 {
    let module = capture(closed, 0);
    set_slot(module, slots::LINKED, modules);
    // One without requests can be linked by now, through another root.
    if status(module) == LINKING {
        set_status(module, UNLINKED);
    }
    undefined_value()
}

extern "C" fn request_failed(closed: *const ClosureHeader, _this: JsThis, error: f64) -> f64 {
    let module = capture(closed, 0);
    set_slot(module, slots::ERROR, error);
    set_status(module, ERRORED);
    crate::exception::throw_program_value(error)
}

extern "C" fn graph_linked(closed: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    instantiate(capture(closed, 0));
    undefined_value()
}

fn realm(module: f64) -> (de::module::Realm, f64) {
    let context = slot(module, slots::CONTEXT);
    let state = if JSValue::from_bits(context.to_bits()).is_undefined() {
        main_context_state()
    } else {
        require_context_state(context, "options.context")
    };
    let realm = de::module::Realm {
        global: f64::from_bits(state.global_this_bits),
        intrinsics: f64::from_bits(state.intrinsics_bits),
        strings_allowed: state.strings_allowed,
        wasm_allowed: state.wasm_allowed,
    };
    (realm, f64::from_bits(state.lexical_env_bits))
}

/// Give every unlinked module that `root` reaches its scope, its imports and
/// its namespace, or throw and leave them all unlinked.
fn instantiate(root: f64) {
    if status(root) != UNLINKED {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let root = scope.root_nanbox_f64(root);
    let graph = scope.root_nanbox_f64(array_value(crate::array::js_array_alloc(0)));
    list_push(&graph, root.get_nanbox_f64());
    let mut texts: Vec<Rc<ModuleText>> = Vec::new();
    while (texts.len() as u32) < list_len(graph.get_nanbox_f64()) {
        let index = texts.len() as u32;
        let module = scope.root_nanbox_f64(list_get(graph.get_nanbox_f64(), index));
        let text = Rc::new(text_of(module.get_nanbox_f64()));
        if let Some(request) = text.requests.first()
            && list_len(slot(module.get_nanbox_f64(), slots::LINKED)) != text.requests.len() as u32
        {
            let why = if index == 0 {
                "is not yet fulfilled".to_string()
            } else {
                let name = string_from_value(slot(module.get_nanbox_f64(), slots::IDENTIFIER));
                let name = name.unwrap_or_default();
                format!("can not be resolved on module '{name}' that is not linked")
            };
            throw_link_failure(&request.specifier, &why);
        }
        for index in 0..text.requests.len() as u32 {
            let linked = list_get(slot(module.get_nanbox_f64(), slots::LINKED), index);
            let known = (0..list_len(graph.get_nanbox_f64()))
                .any(|at| list_get(graph.get_nanbox_f64(), at).to_bits() == linked.to_bits());
            if status(linked) < LINKED && !known {
                list_push(&graph, linked);
            }
        }
        let imports = crate::object::js_object_alloc_null_proto(0, text.imports.len() as u32);
        let imports = scope.root_nanbox_f64(object_value(imports));
        let (realm, lexical) = realm(module.get_nanbox_f64());
        let env = de::module::instantiate(&text, realm, lexical, imports.get_nanbox_f64());
        set_slot(module.get_nanbox_f64(), slots::SCOPE, env);
        set_slot(
            module.get_nanbox_f64(),
            slots::IMPORTS,
            imports.get_nanbox_f64(),
        );
        texts.push(text);
    }
    let bound = {
        // The cells hold plain values.
        let _no_move = crate::gc::GcSuppressScope::new();
        let modules = (0..texts.len() as u32).map(|at| list_get(graph.get_nanbox_f64(), at));
        let known = modules
            .map(f64::to_bits)
            .zip(texts.iter().cloned())
            .collect();
        let mut resolver = Resolver { texts: known };
        (0..texts.len()).try_for_each(|at| {
            resolver.bind(list_get(graph.get_nanbox_f64(), at as u32), &texts[at])
        })
    };
    if let Err(message) = bound {
        throw_syntax(&message);
    }
    for index in 0..texts.len() as u32 {
        set_status(list_get(graph.get_nanbox_f64(), index), LINKED);
    }
}

enum Found {
    Cell(Cell),
    Nothing,
    Ambiguous,
}

/// Resolves exports through the graph. Nothing moves while one is alive.
struct Resolver {
    texts: Vec<(u64, Rc<ModuleText>)>,
}

impl Resolver {
    fn text(&mut self, module: f64) -> Rc<ModuleText> {
        let bits = module.to_bits();
        if let Some((_, text)) = self.texts.iter().find(|(known, _)| *known == bits) {
            return text.clone();
        }
        let text = Rc::new(text_of(module));
        self.texts.push((bits, text.clone()));
        text
    }

    fn requested(
        &mut self,
        module: f64,
        request: usize,
        what: &What,
        seen: &mut Vec<(u64, String)>,
    ) -> Found {
        let from = list_get(slot(module, slots::LINKED), request as u32);
        match what {
            What::Name(name) => self.resolve(from, name, seen),
            What::Namespace => Found::Cell(Cell {
                holder: from,
                name: String::new(),
                kind: Holder::Module,
            }),
        }
    }

    /// Where the export `name` of `module` lives.
    fn resolve(&mut self, module: f64, name: &str, seen: &mut Vec<(u64, String)>) -> Found {
        if is_synthetic(module) {
            let holder = slot(module, slots::VALUES);
            let has = crate::object::js_object_has_own(holder, string_value(name));
            return if JSValue::from_bits(has.to_bits()).as_bool() {
                Found::Cell(Cell {
                    holder,
                    name: name.to_string(),
                    kind: Holder::Values,
                })
            } else {
                Found::Nothing
            };
        }
        let step = (module.to_bits(), name.to_string());
        if seen.contains(&step) {
            return Found::Nothing;
        }
        seen.push(step);
        let text = self.text(module);
        if let Some(export) = text.exports.iter().find(|export| export.name == name) {
            return match &export.origin {
                Origin::Request(request, what) => self.requested(module, *request, what, seen),
                Origin::Local(local) => {
                    match text.imports.iter().find(|import| import.local == *local) {
                        Some(import) => self.requested(module, import.request, &import.what, seen),
                        None => Found::Cell(Cell {
                            holder: slot(module, slots::SCOPE),
                            name: local.clone(),
                            kind: Holder::Scope,
                        }),
                    }
                }
            };
        }
        let mut found = Found::Nothing;
        if name == "default" {
            return found;
        }
        for request in &text.stars {
            let from = list_get(slot(module, slots::LINKED), *request as u32);
            match (&found, self.resolve(from, name, seen)) {
                (_, Found::Ambiguous) => return Found::Ambiguous,
                (_, Found::Nothing) => {}
                (Found::Cell(known), Found::Cell(other)) => {
                    let same = known.holder.to_bits() == other.holder.to_bits()
                        && known.name == other.name
                        && known.kind == other.kind;
                    if !same {
                        return Found::Ambiguous;
                    }
                }
                (_, cell) => found = cell,
            }
        }
        found
    }

    fn export_names(&mut self, module: f64, seen: &mut Vec<u64>, names: &mut Vec<String>) {
        if is_synthetic(module) {
            let keys = crate::object::js_object_keys_value(slot(module, slots::VALUES));
            let keys = array_value(keys);
            names
                .extend((0..list_len(keys)).filter_map(|at| string_from_value(list_get(keys, at))));
            return;
        }
        if seen.contains(&module.to_bits()) {
            return;
        }
        seen.push(module.to_bits());
        let text = self.text(module);
        names.extend(text.exports.iter().map(|export| export.name.clone()));
        for request in &text.stars {
            let from = list_get(slot(module, slots::LINKED), *request as u32);
            let mut more = Vec::new();
            self.export_names(from, seen, &mut more);
            names.extend(more.into_iter().filter(|name| name != "default"));
        }
    }

    /// Bind the imports of `module` and make its namespace.
    fn bind(&mut self, module: f64, text: &ModuleText) -> Result<(), String> {
        let missing = |request: usize, name: &str, found: &Found| {
            let specifier = &text.requests[request].specifier;
            let fault = match found {
                Found::Ambiguous => "contains conflicting star exports for name",
                _ => "does not provide an export named",
            };
            format!("The requested module '{specifier}' {fault} '{name}'")
        };
        let scope = crate::gc::RuntimeHandleScope::new();
        let imports = scope.root_nanbox_f64(slot(module, slots::IMPORTS));
        for import in &text.imports {
            let cell = match self.requested(module, import.request, &import.what, &mut Vec::new()) {
                Found::Cell(cell) => cell,
                found => {
                    let name = match &import.what {
                        What::Name(name) => name,
                        What::Namespace => "*",
                    };
                    return Err(missing(import.request, name, &found));
                }
            };
            let getter = cell_getter(&cell, &scope.root_nanbox_f64(cell.holder));
            install_accessor(&imports, &import.local, getter, true);
        }
        let mut names = Vec::new();
        self.export_names(module, &mut Vec::new(), &mut names);
        crate::cold_sort::sort_by(&mut names, |a, b| a.cmp(b));
        names.dedup();
        let mut cells = Vec::new();
        for name in names {
            let cell = match self.resolve(module, &name, &mut Vec::new()) {
                Found::Cell(cell) => cell,
                found => {
                    let own = text.exports.iter().find(|export| export.name == name);
                    match own.map(|export| &export.origin) {
                        Some(Origin::Request(request, What::Name(name))) => {
                            return Err(missing(*request, name, &found));
                        }
                        // Two stars that disagree export no such name.
                        _ => continue,
                    }
                }
            };
            cells.push((name, cell));
        }
        set_slot(module, slots::NAMESPACE, new_namespace(cells));
        Ok(())
    }
}

/// Captures: the holder of the value, its name there, the kind of holder.
extern "C" fn read_cell(closed: *const ClosureHeader, _this: JsThis) -> f64 {
    let holder = capture(closed, 0);
    let name = string_from_value(capture(closed, 1)).unwrap_or_default();
    match Holder::of(capture(closed, 2)) {
        Holder::Scope => de::script_binding(holder, &name),
        Holder::Values => object_ptr_from_value(holder)
            .map_or_else(undefined_value, |from| get_field(from, &name)),
        Holder::Module => slot(holder, slots::NAMESPACE),
    }
}

// ── evaluating ─────────────────────────────────────────────────────────────

pub extern "C" fn js_vm_module_evaluate(module: f64, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let module = scope.root_nanbox_f64(module);
    let options = scope.root_nanbox_f64(options);
    settled(|| {
        require_module(module.get_nanbox_f64(), "Module");
        let given = options.get_nanbox_f64();
        if !JSValue::from_bits(given.to_bits()).is_undefined() && !value_is_object_like(given) {
            throw_invalid_arg(&format!(
                "The \"options\" argument must be of type object. Received {}",
                crate::fs::validate::describe_received(given)
            ));
        }
        if !matches!(
            status(module.get_nanbox_f64()),
            LINKED | EVALUATED | ERRORED
        ) {
            return throw_vm_status("Module status must be one of linked, evaluated, or errored");
        }
        match evaluate(&module) {
            Ok(()) => undefined_value(),
            Err(error) => crate::exception::throw_program_value(error),
        }
    })
}

/// Run `module` after the modules it imports, each once.
fn evaluate(module: &RuntimeHandle<'_>) -> Result<(), f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let open = scope.root_nanbox_f64(array_value(crate::array::js_array_alloc(0)));
    let outcome = evaluate_graph(module, &open);
    if let Err(error) = outcome {
        for index in 0..list_len(open.get_nanbox_f64()) {
            let module = list_get(open.get_nanbox_f64(), index);
            set_slot(module, slots::ERROR, error);
            set_status(module, ERRORED);
        }
    }
    outcome.map(|_| ())
}

/// `open` has the modules whose import cycle still runs: a cycle ends, or
/// fails, as one. The answer is the place there of the first module that
/// `module` leads back to.
fn evaluate_graph(module: &RuntimeHandle<'_>, open: &RuntimeHandle<'_>) -> Result<u32, f64> {
    let this = module.get_nanbox_f64();
    match status(this) {
        LINKED => {}
        ERRORED => return Err(slot(this, slots::ERROR)),
        _ => {
            let list = open.get_nanbox_f64();
            let place =
                (0..list_len(list)).find(|at| list_get(list, *at).to_bits() == this.to_bits());
            return Ok(place.unwrap_or(u32::MAX));
        }
    }
    set_status(this, EVALUATING);
    let place = list_len(open.get_nanbox_f64());
    list_push(open, this);
    let mut first = place;
    if is_synthetic(module.get_nanbox_f64()) {
        run_synthetic(module)?;
    } else {
        for index in 0..list_len(slot(module.get_nanbox_f64(), slots::LINKED)) {
            let scope = crate::gc::RuntimeHandleScope::new();
            let linked = list_get(slot(module.get_nanbox_f64(), slots::LINKED), index);
            first = first.min(evaluate_graph(&scope.root_nanbox_f64(linked), open)?);
        }
        run_text(module)?;
    }
    if first == place {
        for _ in place..list_len(open.get_nanbox_f64()) {
            let list = crate::value::js_nanbox_get_pointer(open.get_nanbox_f64());
            let module = crate::array::js_array_pop_f64(list as *mut ArrayHeader);
            set_status(module, EVALUATED);
        }
    }
    Ok(first)
}

fn run_synthetic(module: &RuntimeHandle<'_>) -> Result<f64, f64> {
    crate::exception::js_call_catching(|| {
        let this = module.get_nanbox_f64();
        // SAFETY: the callable that the constructor checked, no arguments.
        unsafe {
            crate::closure::native_call_value_this(
                slot(this, slots::EVALUATE),
                JsThis::from_f64(this),
                std::ptr::null(),
                0,
            )
        }
    })
}

fn run_text(module: &RuntimeHandle<'_>) -> Result<f64, f64> {
    crate::exception::js_call_catching(|| {
        let script = slot(module.get_nanbox_f64(), slots::SCRIPT);
        let script = string_from_value(script).unwrap_or_default();
        let awaits = awaits(module.get_nanbox_f64());
        let (realm, _) = realm(module.get_nanbox_f64());
        let env = slot(module.get_nanbox_f64(), slots::SCOPE);
        de::module::run(&script, awaits, realm, env);
        undefined_value()
    })
}

// ── the members of one class ───────────────────────────────────────────────

pub extern "C" fn js_vm_source_text_module_dependency_specifiers(module: f64) -> f64 {
    require_module(module, "SourceTextModule");
    slot(module, slots::SPECIFIERS)
}

pub extern "C" fn js_vm_source_text_module_module_requests(module: f64) -> f64 {
    require_module(module, "SourceTextModule");
    slot(module, slots::REQUESTS)
}

pub extern "C" fn js_vm_source_text_module_create_cached_data(module: f64) -> f64 {
    require_module(module, "SourceTextModule");
    if status(module) >= EVALUATING {
        return throw_vm_module_cannot_create_cached_data();
    }
    let source = string_from_value(slot(module, slots::SOURCE)).unwrap_or_default();
    cached_data_buffer(
        CACHE_KIND_MODULE,
        source_hash(CACHE_KIND_MODULE, &source, &[]),
    )
}

pub extern "C" fn js_vm_source_text_module_link_requests(module: f64, modules: f64) -> f64 {
    require_module(module, "SourceTextModule");
    if status(module) != UNLINKED {
        return throw_vm_status("Module status must be unlinked");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let module = scope.root_nanbox_f64(module);
    let modules = scope.root_nanbox_f64(modules);
    if array_ptr_from_value(modules.get_nanbox_f64()).is_none() {
        let received = crate::fs::validate::describe_received(modules.get_nanbox_f64());
        throw_invalid_arg(&format!(
            "The \"modules\" argument must be an instance of Array. Received {received}"
        ));
    }
    let given = list_len(modules.get_nanbox_f64());
    let expected = list_len(slot(module.get_nanbox_f64(), slots::REQUESTS));
    if given != expected {
        crate::fs::validate::throw_error_with_code(
            &format!("Expected {expected} modules, got {given}"),
            "ERR_MODULE_LINK_MISMATCH",
        );
    }
    let linked = scope.root_nanbox_f64(array_value(crate::array::js_array_alloc(given)));
    for index in 0..given {
        let value = list_get(modules.get_nanbox_f64(), index);
        if !is_module(value) {
            return throw_not_module();
        }
        let context = slot(module.get_nanbox_f64(), slots::CONTEXT);
        if slot(value, slots::CONTEXT).to_bits() != context.to_bits() {
            return throw_different_context();
        }
        list_push(&linked, value);
    }
    set_slot(
        module.get_nanbox_f64(),
        slots::LINKED,
        linked.get_nanbox_f64(),
    );
    undefined_value()
}

pub extern "C" fn js_vm_source_text_module_instantiate(module: f64) -> f64 {
    require_module(module, "SourceTextModule");
    if status(module) != UNLINKED {
        return throw_vm_status("Module status must be unlinked");
    }
    instantiate(module);
    undefined_value()
}

pub extern "C" fn js_vm_source_text_module_has_top_level_await(module: f64) -> f64 {
    require_module(module, "SourceTextModule");
    bool_value(awaits(module))
}

pub extern "C" fn js_vm_source_text_module_has_async_graph(module: f64) -> f64 {
    require_module(module, "SourceTextModule");
    if status(module) < LINKED {
        return throw_vm_status("Module status must be instantiated");
    }
    // Reads only: nothing below allocates on the heap.
    let mut graph = vec![module];
    let mut next = 0;
    while let Some(&module) = graph.get(next) {
        next += 1;
        if is_synthetic(module) {
            continue;
        }
        if awaits(module) {
            return bool_value(true);
        }
        for linked in linked_modules(module) {
            if !graph
                .iter()
                .any(|known| known.to_bits() == linked.to_bits())
            {
                graph.push(linked);
            }
        }
    }
    bool_value(false)
}

pub extern "C" fn js_vm_synthetic_module_set_export(module: f64, name: f64, value: f64) -> f64 {
    require_module(module, "SyntheticModule");
    let scope = crate::gc::RuntimeHandleScope::new();
    let module = scope.root_nanbox_f64(module);
    let value = scope.root_nanbox_f64(value);
    crate::validators::validate_string(name, "name");
    let name = string_from_value(name).unwrap_or_default();
    let key = string_value(&name);
    let values = slot(module.get_nanbox_f64(), slots::VALUES);
    let known = is_synthetic(module.get_nanbox_f64())
        && JSValue::from_bits(crate::object::js_object_has_own(values, key).to_bits()).as_bool();
    if !known {
        return throw_reference_error_no_code(&format!("Export '{name}' is not defined in module"));
    }
    set_value_field(
        slot(module.get_nanbox_f64(), slots::VALUES),
        &name,
        value.get_nanbox_f64(),
    );
    undefined_value()
}
