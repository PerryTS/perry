use super::*;
use database::{CORE, closed, db};

pub(super) static FAMILY: Family = Family {
    class_id: ids::BS3_STATEMENT,
    name: "Statement",
    constructor_export: None,
    constructor_length: 0,
    links_owner: false,
    install_prototype: install,
};
fn install(p: &mut Proto) {
    for (name, body) in [
        (
            "run",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Statement.prototype.run", constructible = true,
                    effects = {
                        coerce(rest(0), OwnKeys);
                        reads(values(rest(0)), strkey(rest(0)), elems(rest(0)));
                        calls(islot(islot(this, core), verbose), this = prim(undefined),
                            args = [prim(str)]);
                        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)
                            | fresh("node:better-sqlite3.SqliteError.prototype",
                            fields = {message: prim(str), code: prim(str)}));
                        returns(fresh(Object.prototype,
                            fields = {changes: prim(num), lastInsertRowid: prim(num | bigint)}))
                    }
                )]
                export crate::sqlite::bs3::statement::ps_bs3_run, 1;
                with_rest(0), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
        ),
        (
            "get",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Statement.prototype.get", constructible = true,
                    effects = {
                        coerce(rest(0), OwnKeys);
                        reads(values(rest(0)), strkey(rest(0)), elems(rest(0)));
                        calls(islot(islot(this, core), verbose), this = prim(undefined),
                            args = [prim(str)]);
                        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)
                            | fresh("node:better-sqlite3.SqliteError.prototype",
                            fields = {message: prim(str), code: prim(str)}));
                        returns(unknown)
                    }
                )]
                export crate::sqlite::bs3::statement::ps_bs3_get, 1;
                with_rest(0), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
        ),
        (
            "all",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Statement.prototype.all", constructible = true,
                    effects = {
                        coerce(rest(0), OwnKeys);
                        reads(values(rest(0)), strkey(rest(0)), elems(rest(0)));
                        calls(islot(islot(this, core), verbose), this = prim(undefined),
                            args = [prim(str)]);
                        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)
                            | fresh("node:better-sqlite3.SqliteError.prototype",
                            fields = {message: prim(str), code: prim(str)}));
                        returns(array(unknown))
                    }
                )]
                export crate::sqlite::bs3::statement::all, 1;
                with_rest(0), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
        ),
        (
            "raw",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Statement.prototype.raw", constructible = true,
                    effects = {
                        throws(fresh(TypeError.prototype));
                        returns(this)
                    }
                )]
                export native_args crate::sqlite::bs3::statement::raw, 0; with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
        ),
        (
            "safeIntegers",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Statement.prototype.safeIntegers", constructible = true,
                    effects = {
                        throws(fresh(TypeError.prototype));
                        returns(this)
                    }
                )]
                export native_args crate::sqlite::bs3::statement::safe_integers, 0; with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
        ),
        (
            "columns",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Statement.prototype.columns", constructible = true,
                    effects = {
                        throws(fresh(TypeError.prototype));
                        returns(array(unknown))
                    }
                )]
                export crate::sqlite::bs3::statement::columns, 0;
                with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
        ),
    ] {
        p.data(
            name,
            payload::ordinary_function(name, body, 0),
            true,
            true,
            true,
        );
    }
}
fn getter() -> f64 {
    let info = perry_runtime::fn_info!(
        #[realm(
            "node:better-sqlite3.Statement.busy.<get>", provider = closure,
            kind = function,
            effects = {
                throws(fresh(TypeError.prototype));
                returns(prim(bool))
            }
        )]
        export crate::sqlite::bs3::statement::busy, 0;
        with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
    );
    boxed(closure::js_closure_alloc(info, 0))
}
const DATABASE_KEY: &str = owner_text!("database");

pub(super) fn layout() -> f64 {
    owner::private_class(
        &FAMILY,
        || perry_runtime::realm_decl! { birth perry_runtime::object::js_object_alloc(0, 0); realm { "node:better-sqlite3.Statement.prototype", members = { run, attrs = writable | enumerable | configurable; get, attrs = writable | enumerable | configurable; all, attrs = writable | enumerable | configurable; raw, attrs = writable | enumerable | configurable; safeIntegers, attrs = writable | enumerable | configurable; columns, attrs = writable | enumerable | configurable; constructor; }; } },
        perry_runtime::fn_info!(
            #[realm(
                "node:better-sqlite3.Statement",
                kind = constructor, attrs = {prototype = writable},
                effects = {
                    throws(fresh(TypeError.prototype));
                    returns(never)
                }
            )]
            export crate::sqlite::bs3::statement::private_ctor, 0;
            with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
        ),
        true,
    );
    owner::owned_layout(
        &FAMILY,
        &["reader", "readonly", "source", DATABASE_KEY],
        owner_text!("busy"),
        getter(),
    )
}
struct Statement {
    vm: *mut ffi::sqlite3_stmt,
    live: Rc<Cell<bool>>,
    reader: bool,
    locked: bool,
    bound: bool,
    raw: bool,
    safe: bool,
}
/// Its drop finalizes a statement of the shared connection.
impl perry_runtime::native_payload::Payload for Statement {
    const RELEASE: perry_runtime::native_payload::ReleaseKind =
        perry_runtime::native_payload::ReleaseKind::Foreign;
}
impl Drop for Statement {
    fn drop(&mut self) {
        if self.live.get() {
            unsafe {
                ffi::sqlite3_finalize(self.vm);
            }
        }
    }
}
impl Statement {
    fn unlocked(&self) {
        if self.locked {
            type_error("This statement is busy executing a query")
        }
    }
    fn reader(&self, method: &str) {
        if !self.reader {
            if method.is_empty() {
                type_error("This statement does not return data. Use run() instead")
            }
            type_error(&message(&[
                owner_text!("The "),
                method,
                "() method is only for statements that return data",
            ]))
        }
    }
}
fn empty_tail(mut tail: &[u8]) -> bool {
    loop {
        match tail {
            [] => return true,
            [b' ' | b';' | 9..=13, rest @ ..] => tail = rest,
            [b'-', b'-', rest @ ..] => {
                tail = rest
                    .iter()
                    .position(|&c| c == b'\n')
                    .map_or(&[][..], |i| &rest[i + 1..])
            }
            [b'/', b'*', rest @ ..] => {
                tail = rest
                    .windows(2)
                    .position(|w| w == b"*/")
                    .map_or(&[][..], |i| &rest[i + 2..])
            }
            _ => return false,
        }
    }
}

pub(super) unsafe fn compile(
    layout: f64,
    core: f64,
    source: f64,
    wrapper: f64,
    pragma: bool,
    explain: bool,
) -> f64 {
    let conn = db(core);
    conn.available(pragma);
    let raw = conn.raw;
    let scope = Scope::new();
    let core = scope.root_nanbox_f64(core);
    let source = scope.root_nanbox_f64(source);
    let wrapper = scope.root_nanbox_f64(wrapper);
    let layout = scope.root_nanbox_f64(layout);
    let text = rt::string::stable_utf8_z(source.get_nanbox_f64()).unwrap();
    let flags = if pragma || explain {
        0
    } else {
        ffi::SQLITE_PREPARE_PERSISTENT
    };
    let mut vm = ptr::null_mut();
    let mut tail = ptr::null();
    let guard = payload::enter(core.get_nanbox_f64(), &CORE).unwrap();
    let rc = ffi::sqlite3_prepare_v3(
        raw,
        text.as_ptr().cast(),
        text.len().try_into().unwrap_or(-1),
        flags,
        &mut vm,
        &mut tail,
    );
    let multiple =
        rc == ffi::SQLITE_OK && !vm.is_null() && !empty_tail(CStr::from_ptr(tail).to_bytes());
    drop(text);
    database::finish(&core, guard);
    if rc != ffi::SQLITE_OK {
        error::raise(raw)
    }
    if vm.is_null() {
        range("The supplied SQL string contains no statements")
    }
    if multiple {
        ffi::sqlite3_finalize(vm);
        range("The supplied SQL string contains more than one statement")
    }
    let reader = pragma || ffi::sqlite3_column_count(vm) > 0;
    let readonly = ffi::sqlite3_stmt_readonly(vm) != 0;
    let payload = Statement {
        vm,
        reader,
        live: db(core.get_nanbox_f64()).live.clone(),
        locked: false,
        bound: explain,
        raw: false,
        safe: false,
    };
    let size = std::mem::size_of::<Statement>()
        + ffi::sqlite3_stmt_status(vm, ffi::SQLITE_STMTSTATUS_MEMUSED, 0).max(0) as usize;
    let reader = scope.root_nanbox_f64(bool_f64(reader));
    let readonly = scope.root_nanbox_f64(bool_f64(readonly));
    owner::alloc_owned(
        &FAMILY,
        payload,
        size,
        &layout,
        &core,
        [&reader, &readonly, &source, &wrapper],
        getter(),
    )
}
unsafe fn statement<'a>(v: f64) -> &'a mut Statement {
    payload::payload_mut(v, &FAMILY).unwrap_or_else(|_| type_error("Illegal invocation"))
}
unsafe fn owned<'a>(v: f64) -> (&'a mut Statement, f64) {
    owner::borrow_owned(v, &FAMILY).unwrap_or_else(|_| type_error("Illegal invocation"))
}
#[cfg(test)]
pub(super) fn statement_core(value: f64) -> f64 {
    unsafe { owned(value).1 }
}
extern "C" fn busy(_: *const FnObject, this: JsThis) -> f64 {
    let stmt = unsafe { statement(this.as_f64()) };
    bool_f64(stmt.live.get() && stmt.locked)
}
unsafe extern "C" fn raw(_: *const FnObject, this: JsThis, args: *const f64, len: usize) -> f64 {
    toggle(this.as_f64(), (len != 0).then(|| *args), true)
}
// Retained A1 benchmark objects call the synthetic entry with a rest array.
// Real imports use the ordinary argument-slice ABI below.
#[cfg(feature = "sqlite-owner-bench")]
#[unsafe(no_mangle)]
extern "C" fn ps_bs3_safe(_: *const FnObject, this: JsThis, args: f64) -> f64 {
    toggle(
        this.as_f64(),
        (length(args) != 0).then(|| at(args, 0)),
        false,
    )
}
unsafe extern "C" fn safe_integers(
    _: *const FnObject,
    this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    toggle(this.as_f64(), (len != 0).then(|| *args), false)
}
fn toggle(this: f64, arg: Option<f64>, raw: bool) -> f64 {
    unsafe {
        let (stmt, core) = owned(this);
        if raw {
            stmt.reader("raw")
        }
        db(core).idle(false);
        stmt.unlocked();
        let flag = if let Some(value) = arg {
            let arg = js(value);
            if !arg.is_bool() {
                type_error("Expected first argument to be a boolean")
            }
            arg.as_bool()
        } else {
            true
        };
        if raw {
            stmt.raw = flag
        } else {
            stmt.safe = flag
        }
        this
    }
}
extern "C" fn columns(_: *const FnObject, this: JsThis) -> f64 {
    unsafe {
        let s = Scope::new();
        let this = s.root_nanbox_f64(this.as_f64());
        let (stmt, core) = owned(this.get_nanbox_f64());
        stmt.reader("columns");
        db(core).available(false);
        let vm = stmt.vm;
        let count = ffi::sqlite3_column_count(vm);
        let result = s.root_nanbox_f64(boxed(rt::js_array_alloc(count as u32)));
        for i in 0..count {
            let row = Scope::new();
            let obj = row.root_nanbox_f64(record(5));
            let m = column_metadata(vm, i);
            for (key, ptr) in [
                ("name", m.name),
                ("column", m.column),
                ("table", m.table),
                (DATABASE_KEY, m.database),
                ("type", m.declared_type),
            ] {
                let v = f64_from_jsvalue(sqlite_c_string_value(ptr));
                owner::data(obj.get_nanbox_f64(), key, v, true);
            }
            push(&result, obj.get_nanbox_f64());
        }
        result.get_nanbox_f64()
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Run,
    First,
    All,
}
#[unsafe(no_mangle)]
extern "C" fn ps_bs3_run(_: *const FnObject, this: JsThis, args: f64) -> f64 {
    unsafe { execute(this.as_f64(), args, Mode::Run) }
}
#[unsafe(no_mangle)]
extern "C" fn ps_bs3_get(_: *const FnObject, this: JsThis, args: f64) -> f64 {
    unsafe { execute(this.as_f64(), args, Mode::First) }
}
extern "C" fn all(_: *const FnObject, this: JsThis, args: f64) -> f64 {
    unsafe { execute(this.as_f64(), args, Mode::All) }
}

unsafe fn execute(this: f64, args: f64, mode: Mode) -> f64 {
    let s = Scope::new();
    let this = s.root_nanbox_f64(this);
    let args = s.root_nanbox_f64(args);
    let (stmt, core) = owned(this.get_nanbox_f64());
    if mode != Mode::Run {
        stmt.reader("")
    }
    if !stmt.live.get() {
        closed()
    }
    let core = s.root_nanbox_f64(core);
    let conn = db(core.get_nanbox_f64());
    conn.available(false);
    stmt.unlocked();
    conn.idle(mode == Mode::Run);
    let (vm, raw, safe, bound) = (stmt.vm, stmt.raw, stmt.safe, stmt.bound);
    let (verbose, handle) = (conn.verbose, conn.raw);
    let guard = payload::enter(core.get_nanbox_f64(), &CORE).unwrap();
    conn.busy = true;
    let outcome = rt::exception::catch_thrown(|| {
        bind::apply(vm, &args, bound);
        if verbose && !database::log(guard.owner_link(), vm) {
            return undef();
        }
        match mode {
            Mode::Run => {
                let before = ffi::sqlite3_total_changes(handle);
                ffi::sqlite3_step(vm);
                before as f64
            }
            Mode::First => {
                if ffi::sqlite3_step(vm) == ffi::SQLITE_ROW {
                    row(vm, raw, safe)
                } else {
                    undef()
                }
            }
            Mode::All => {
                let out = s.root_nanbox_f64(boxed(rt::js_array_alloc(8)));
                while ffi::sqlite3_step(vm) == ffi::SQLITE_ROW {
                    push(&out, row(vm, raw, safe));
                }
                out.get_nanbox_f64()
            }
        }
    });
    // Even a throwing getter, logger or row conversion leaves the VM reusable.
    let rc = ffi::sqlite3_reset(vm);
    if !bound {
        ffi::sqlite3_clear_bindings(vm);
    }
    database::finish(&core, guard);
    let value = outcome.unwrap_or_else(|err| rt::exception::rethrow_caught(err));
    if rc != ffi::SQLITE_OK {
        error::raise(handle)
    }
    if mode != Mode::Run {
        return value;
    }
    let changes = if ffi::sqlite3_total_changes(handle) == value as i32 {
        0
    } else {
        ffi::sqlite3_changes(handle)
    };
    let id = ffi::sqlite3_last_insert_rowid(handle);
    // Convert first. build_record roots both physical slots across allocation.
    let id = integer(id, safe);
    boxed(object::runtime_layouts::RECORD_F0_0::build_record(&mut [
        changes as f64,
        id,
    ]))
}
fn integer(n: i64, safe: bool) -> f64 {
    if safe {
        f64_from_jsvalue(JSValue::bigint_ptr(rt::bigint::js_bigint_from_i64(n)))
    } else {
        n as f64
    }
}
unsafe fn column(vm: *mut ffi::sqlite3_stmt, i: c_int, safe: bool) -> f64 {
    match ffi::sqlite3_column_type(vm, i) {
        ffi::SQLITE_INTEGER => integer(ffi::sqlite3_column_int64(vm, i), safe),
        ffi::SQLITE_FLOAT => ffi::sqlite3_column_double(vm, i),
        ffi::SQLITE_TEXT => f64_from_jsvalue(column_text(vm, i)),
        ffi::SQLITE_BLOB => {
            let ptr = ffi::sqlite3_column_blob(vm, i).cast::<u8>();
            let bytes = if ptr.is_null() {
                &[]
            } else {
                std::slice::from_raw_parts(ptr, ffi::sqlite3_column_bytes(vm, i) as usize)
            };
            rt::buffer::bytes::from_slice(rt::buffer::bytes::Brand::Buffer, bytes)
        }
        _ => null_f64(),
    }
}
unsafe fn row(vm: *mut ffi::sqlite3_stmt, raw: bool, safe: bool) -> f64 {
    let scope = Scope::new();
    let n = ffi::sqlite3_column_count(vm);
    let row = scope.root_nanbox_f64(if raw {
        boxed(rt::js_array_alloc(n as u32))
    } else {
        record(n as u32)
    });
    // Upstream rowFactory switches the entire row to strict assignment
    // when any label is __proto__. The prototype can then intercept later
    // keys. Inspect the current labels after step (SQLite can reprepare).
    let assign = !raw
        && (0..n)
            .any(|i| CStr::from_ptr(ffi::sqlite3_column_name(vm, i)).to_bytes() == b"__proto__");
    for i in 0..n {
        let v = column(vm, i, safe);
        if raw {
            push(&row, v);
            continue;
        }
        let name = CStr::from_ptr(ffi::sqlite3_column_name(vm, i)).to_string_lossy();
        let v = scope.root_nanbox_f64(v);
        let k = key(&name);
        if assign {
            let target = row.get_nanbox_f64();
            rt::proxy::js_put_value_set(target, k, v.get_nanbox_f64(), target, 1);
        } else {
            object::js_object_literal_define(row.get_nanbox_f64(), k, v.get_nanbox_f64());
        }
    }
    row.get_nanbox_f64()
}

// Iterator entry and public bind are separate API slices. Exercise their
// VM states here without making extra methods visible on Statement.
#[cfg(test)]
pub(super) unsafe fn set_locked(this: f64, locked: bool) {
    statement(this).locked = locked;
}
#[cfg_attr(not(test), allow(dead_code))]
pub(super) unsafe fn bind_once(this: f64, args: &Root<'_>) {
    let scope = Scope::new();
    let this = scope.root_nanbox_f64(this);
    let (stmt, core) = owned(this.get_nanbox_f64());
    if stmt.bound {
        type_error("The bind() method can only be invoked once per statement object")
    }
    let core = scope.root_nanbox_f64(core);
    let conn = db(core.get_nanbox_f64());
    conn.available(false);
    stmt.unlocked();
    let vm = stmt.vm;
    let guard = payload::enter(core.get_nanbox_f64(), &CORE).unwrap();
    conn.busy = true;
    let outcome = rt::exception::catch_thrown(|| {
        bind::apply(vm, args, false);
        undef()
    });
    if outcome.is_err() {
        ffi::sqlite3_clear_bindings(vm);
    }
    database::finish(&core, guard);
    outcome.unwrap_or_else(|err| rt::exception::rethrow_caught(err));
    statement(this.get_nanbox_f64()).bound = true;
}

extern "C" fn private_ctor(c: *const FnObject, _: JsThis) -> f64 {
    if !owner::constructing(c) {
        type_error("Class constructors cannot be invoked without 'new'")
    }
    type_error("Statements can only be constructed by the db.prepare() method")
}
