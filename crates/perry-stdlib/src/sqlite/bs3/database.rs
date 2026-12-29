use super::*;

static DATABASE: Family = Family {
    class_id: ids::BS3_DATABASE,
    name: "Database",
    links_owner: false,
    constructor_export: None,
    constructor_length: 2,
    install_prototype: |_| {},
};
pub(super) static CORE: Family = Family {
    class_id: ids::BS3_CORE,
    name: "Database",
    links_owner: true,
    constructor_export: None,
    constructor_length: 0,
    install_prototype: install_core,
};
const NAMES: [&str; 5] = ["name", "open", "inTransaction", "readonly", "memory"];

pub(super) struct Db {
    pub raw: *mut ffi::sqlite3,
    pub live: Rc<Cell<bool>>,
    pub busy: bool,
    pub iterators: u32,
    pub verbose: bool,
}
/// Its drop closes the connection.
impl perry_runtime::native_payload::Payload for Db {
    const RELEASE: perry_runtime::native_payload::ReleaseKind =
        perry_runtime::native_payload::ReleaseKind::Foreign;
}
impl Db {
    fn close(&mut self) {
        if self.live.replace(false) {
            unsafe { finalize_and_close(self.raw) }
            self.raw = ptr::null_mut();
        }
    }
    pub fn available(&self, write: bool) {
        if !self.live.get() {
            closed()
        }
        self.idle(write);
    }
    pub fn idle(&self, write: bool) {
        if self.busy || (write && self.iterators != 0) {
            type_error("This database connection is busy executing a query")
        }
    }
}
impl Drop for Db {
    fn drop(&mut self) {
        self.close()
    }
}
pub(super) fn closed() -> ! {
    type_error("The database connection is not open")
}
pub(super) unsafe fn db<'a>(v: f64) -> &'a mut Db {
    payload::payload_mut::<Db>(v, &CORE).unwrap_or_else(|_| type_error("Illegal invocation"))
}

pub(super) fn constructor() -> f64 {
    owner::class_value(
        &DATABASE,
        || {
            perry_runtime::realm_decl! {
                birth perry_runtime::object::js_object_alloc(0, 1);
                realm {
                    "node:better-sqlite3.Database.prototype",
                    members = {
                        constructor;
                        prepare, attrs = writable | enumerable | configurable;
                        exec, attrs = writable | enumerable | configurable;
                        close, attrs = writable | enumerable | configurable;
                    };
                }
            }
        },
        |proto| {
            let symbol = unsafe { rt::symbol::js_symbol_new_empty() };
            let error = error::constructor();
            let mut env = vec![symbol, error];
            {
                perry_runtime::fn_info!(
                    #[realm(
                        "node:better-sqlite3.Database.name.<get>",
                        spec = { name = "name" }, emit = metadata,
                        kind = function, constructible = true,
                        effects = {
                            reads(field(islot(this, core), name));
                            throws(fresh(TypeError.prototype));
                            returns(field(islot(this, core), name))
                        }
                    )]
                    export crate::sqlite::bs3::database::get_name, 0;
                    with_name("name"), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                    bind body, public
                );
                env.push(owner::function_with_captures(
                    public!(name),
                    body,
                    0,
                    &[symbol],
                ));
            }
            {
                perry_runtime::fn_info!(
                    #[realm(
                        "node:better-sqlite3.Database.open.<get>",
                        spec = { name = "open" }, emit = metadata,
                        kind = function, constructible = true,
                        effects = {
                            reads(field(islot(this, core), open));
                            throws(fresh(TypeError.prototype));
                            returns(field(islot(this, core), open))
                        }
                    )]
                    export crate::sqlite::bs3::database::get_open, 0;
                    with_name("open"), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                    bind body, public
                );
                env.push(owner::function_with_captures(
                    public!(name),
                    body,
                    0,
                    &[symbol],
                ));
            }
            {
                perry_runtime::fn_info!(
                    #[realm(
                        "node:better-sqlite3.Database.inTransaction.<get>",
                        spec = { name = "inTransaction" }, emit = metadata,
                        kind = function, constructible = true,
                        effects = {
                            reads(field(islot(this, core), inTransaction));
                            throws(fresh(TypeError.prototype));
                            returns(field(islot(this, core), inTransaction))
                        }
                    )]
                    export crate::sqlite::bs3::database::get_intransaction, 0;
                    with_name("inTransaction"), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                    bind body, public
                );
                env.push(owner::function_with_captures(
                    public!(name),
                    body,
                    0,
                    &[symbol],
                ));
            }
            {
                perry_runtime::fn_info!(
                    #[realm(
                        "node:better-sqlite3.Database.readonly.<get>",
                        spec = { name = "readonly" }, emit = metadata,
                        kind = function, constructible = true,
                        effects = {
                            reads(field(islot(this, core), readonly));
                            throws(fresh(TypeError.prototype));
                            returns(field(islot(this, core), readonly))
                        }
                    )]
                    export crate::sqlite::bs3::database::get_readonly, 0;
                    with_name("readonly"), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                    bind body, public
                );
                env.push(owner::function_with_captures(
                    public!(name),
                    body,
                    0,
                    &[symbol],
                ));
            }
            {
                perry_runtime::fn_info!(
                    #[realm(
                        "node:better-sqlite3.Database.memory.<get>",
                        spec = { name = "memory" }, emit = metadata,
                        kind = function, constructible = true,
                        effects = {
                            reads(field(islot(this, core), memory));
                            throws(fresh(TypeError.prototype));
                            returns(field(islot(this, core), memory))
                        }
                    )]
                    export crate::sqlite::bs3::database::get_memory, 0;
                    with_name("memory"), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                    bind body, public
                );
                env.push(owner::function_with_captures(
                    public!(name),
                    body,
                    0,
                    &[symbol],
                ));
            }
            let ctor = owner::function_with_captures("Database", perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Database",
                    kind = constructor,
                    members = { SqliteError = ref("node:better-sqlite3.SqliteError"), attrs = writable | enumerable | configurable; }, attrs = {prototype = writable},
                    effects = {
                        reads(field(arg(1), readOnly), field(arg(1), memory),
                              field(arg(1), readonly), field(arg(1), fileMustExist),
                              field(arg(1), timeout), field(arg(1), verbose),
                              field(arg(1), nativeBinding), field(arg(1), journalFd));
                        escapes(field(arg(1), verbose));
                        stores(fresh);
                        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)
                            | fresh("node:better-sqlite3.SqliteError.prototype",
                            fields = {message: prim(str), code: prim(str)}));
                        returns(fresh("node:better-sqlite3.Database.prototype",
                            fields = {
                                name: accessor(get = "node:better-sqlite3.Database.name.<get>"),
                                open: accessor(get = "node:better-sqlite3.Database.open.<get>"),
                                inTransaction: accessor(get = "node:better-sqlite3.Database.inTransaction.<get>"),
                                readonly: accessor(get = "node:better-sqlite3.Database.readonly.<get>"),
                                memory: accessor(get = "node:better-sqlite3.Database.memory.<get>")},
                            slots = {core: fresh("node:better-sqlite3.Core.prototype",
                            fields = {memory: prim(bool), readonly: prim(bool), name: prim(str),
                                open: accessor(get = "node:better-sqlite3.Core.open.<get>"),
                                inTransaction: accessor(get = "node:better-sqlite3.Core.inTransaction.<get>")},
                            slots = {verbose: field(arg(1), verbose)})}))
                    }
                )]
                export crate::sqlite::bs3::database::new_db, 2;
                with_declared(2), with_flags(perry_runtime::closure::FN_STRICT)
            ), 2, &env);
            owner::class_prototype(ctor, proto, true);
            define(ctor, key("SqliteError"), error, true, true);
            for (name, body, n) in [
                (
                    "prepare",
                    perry_runtime::fn_info!(
                        #[realm(
                            "node:better-sqlite3.Database.prototype.prepare", constructible = true,
                            effects = {
                                calls(field(islot(this, core), prepare), this = islot(this, core),
                                    args = [arg(0), this, prim(false), prim(false)]);
                                throws(fresh(TypeError.prototype));
                                returns(returned(0))
                            }
                        )]
                        export crate::sqlite::bs3::database::prepare, 1;
                        with_declared(1), with_flags(perry_runtime::closure::FN_STRICT)
                    ),
                    1,
                ),
                (
                    "exec",
                    perry_runtime::fn_info!(
                        #[realm(
                            "node:better-sqlite3.Database.prototype.exec", constructible = true,
                            effects = {
                                calls(field(islot(this, core), exec), this = islot(this, core),
                                    args = [arg(0)]);
                                throws(fresh(TypeError.prototype));
                                returns(this)
                            }
                        )]
                        export crate::sqlite::bs3::database::exec, 1;
                        with_declared(1), with_flags(perry_runtime::closure::FN_STRICT)
                    ),
                    1,
                ),
                (
                    "close",
                    perry_runtime::fn_info!(
                        #[realm(
                            "node:better-sqlite3.Database.prototype.close", constructible = true,
                            effects = {
                                calls(field(islot(this, core), close), this = islot(this, core),
                                    args = []);
                                throws(fresh(TypeError.prototype));
                                returns(this)
                            }
                        )]
                        export crate::sqlite::bs3::database::close, 0;
                        with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
                    ),
                    0,
                ),
            ] {
                owner::data(
                    proto,
                    name,
                    owner::function_with_captures(name, body, n, &[symbol]),
                    true,
                );
            }
            owner::private_class(
                &CORE,
                || {
                    perry_runtime::realm_decl! {
                        birth perry_runtime::object::js_object_alloc(0, 0);
                        realm {
                            "node:better-sqlite3.Core.prototype",
                            members = {
                                prepare, attrs = writable | enumerable | configurable;
                                exec, attrs = writable | enumerable | configurable;
                                close, attrs = writable | enumerable | configurable;
                                constructor;
                            };
                        }
                    }
                },
                {
                    perry_runtime::fn_info!(
                        #[realm(
                            "node:better-sqlite3.Core",
                            spec = { name = "Database" }, emit = metadata,
                            kind = constructor, attrs = {prototype = writable},
                            effects = {
                                throws(fresh(TypeError.prototype));
                                returns(never)
                            }
                        )]
                        export crate::sqlite::bs3::database::core_ctor, 0;
                        with_name("Database"), with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                        bind body, public
                    );
                    debug_assert_eq!(public!(name), CORE.name);
                    body
                },
                true,
            );
            ctor
        },
    )
}
pub(super) fn error_class() -> f64 {
    capture(js(constructor()).as_pointer(), 1)
}

fn install_core(p: &mut Proto) {
    let layout = statement::layout();
    p.data(
        "prepare",
        owner::function_with_captures("prepare", perry_runtime::fn_info!(
            #[realm(
                "node:better-sqlite3.Core.prototype.prepare", constructible = true,
                effects = {
                    throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)
                        | fresh("node:better-sqlite3.SqliteError.prototype",
                        fields = {message: prim(str), code: prim(str)}));
                    returns(fresh("node:better-sqlite3.Statement.prototype",
                        fields = {reader: prim(bool), readonly: prim(bool), source: arg(0), database: arg(1),
                            busy: accessor(get = "node:better-sqlite3.Statement.busy.<get>")},
                        slots = {core: this}))
                }
            )]
            export crate::sqlite::bs3::database::ps_bs3_core_prepare, 4;
            with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
        ), 0, &[layout]),
        true,
        true,
        true,
    );
    p.data(
        "exec",
        payload::ordinary_function(
            "exec",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Core.prototype.exec", constructible = true,
                    effects = {
                        calls(islot(this, verbose), this = prim(undefined),
                            args = [prim(str)]);
                        throws(fresh(TypeError.prototype)
                            | fresh("node:better-sqlite3.SqliteError.prototype",
                            fields = {message: prim(str), code: prim(str)}));
                        returns(prim(undefined))
                    }
                )]
                export crate::sqlite::bs3::database::core_exec, 1;
                with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
            0,
        ),
        true,
        true,
        true,
    );
    p.data(
        "close",
        payload::ordinary_function(
            "close",
            perry_runtime::fn_info!(
                #[realm(
                    "node:better-sqlite3.Core.prototype.close", constructible = true,
                    effects = {
                        throws(fresh(TypeError.prototype));
                        returns(prim(undefined))
                    }
                )]
                export crate::sqlite::bs3::database::core_close, 0;
                with_declared(0), with_flags(perry_runtime::closure::FN_STRICT)
            ),
            0,
        ),
        true,
        true,
        true,
    );
}
fn read(v: f64, k: f64, label: &str) -> f64 {
    if nullish(v) {
        let base = if js(v).is_null() { "null" } else { "undefined" };
        type_error(&message(&[
            "Cannot read properties of ",
            base,
            " (reading '",
            label,
            "')",
        ]))
    }
    if !js(v).is_pointer() {
        return undef();
    }
    owner::get_key(v, k)
}
#[derive(Clone, Copy)]
enum Forward {
    Read,
    Prepare,
    Exec,
    Close,
}
fn forward(c: *const FnObject, this: JsThis, name: &str, arg: Option<f64>, action: Forward) -> f64 {
    let s = Scope::new();
    let this = s.root_nanbox_f64(this.as_f64());
    let arg = arg.map(|v| s.root_nanbox_f64(v));
    let core = s.root_nanbox_f64(read(
        this.get_nanbox_f64(),
        capture(c, 0),
        owner_text!("Symbol()"),
    ));
    let k = key(name);
    let f = read(core.get_nanbox_f64(), k, name);
    if matches!(action, Forward::Read) {
        return f;
    }
    let core = core.get_nanbox_f64();
    if matches!(action, Forward::Prepare) {
        return call(
            f,
            core,
            &[
                arg.unwrap().get_nanbox_f64(),
                this.get_nanbox_f64(),
                bool_f64(false),
                bool_f64(false),
            ],
        );
    }
    if let Some(arg) = arg {
        call(f, core, &[arg.get_nanbox_f64()]);
    } else {
        call(f, core, &[]);
    }
    // Reread the receiver after a possibly allocating override.
    this.get_nanbox_f64()
}
extern "C" fn get_name(c: *const FnObject, this: JsThis) -> f64 {
    forward(c, this, "name", None, Forward::Read)
}
extern "C" fn get_open(c: *const FnObject, this: JsThis) -> f64 {
    forward(c, this, "open", None, Forward::Read)
}
extern "C" fn get_intransaction(c: *const FnObject, this: JsThis) -> f64 {
    forward(c, this, "inTransaction", None, Forward::Read)
}
extern "C" fn get_readonly(c: *const FnObject, this: JsThis) -> f64 {
    forward(c, this, "readonly", None, Forward::Read)
}
extern "C" fn get_memory(c: *const FnObject, this: JsThis) -> f64 {
    forward(c, this, "memory", None, Forward::Read)
}
extern "C" fn prepare(c: *const FnObject, this: JsThis, sql: f64) -> f64 {
    forward(c, this, "prepare", Some(sql), Forward::Prepare)
}
extern "C" fn exec(c: *const FnObject, this: JsThis, sql: f64) -> f64 {
    forward(c, this, "exec", Some(sql), Forward::Exec)
}
extern "C" fn close(c: *const FnObject, this: JsThis) -> f64 {
    forward(c, this, "close", None, Forward::Close)
}

extern "C" fn new_db(c: *const FnObject, this: JsThis, file: f64, opts: f64) -> f64 {
    if !owner::constructing(c) {
        return construct(rt::js_nanbox_pointer(c as i64), &[file, opts]);
    }
    let s = Scope::new();
    let ctor = s.root_raw_const_ptr(c);
    let wrapper = s.root_nanbox_f64(this.as_f64());
    let core = s.root_nanbox_f64(unsafe { open(file, opts) });
    let c = ctor.get_raw_const_ptr::<FnObject>();
    define(
        wrapper.get_nanbox_f64(),
        capture(c, 0),
        core.get_nanbox_f64(),
        false,
        false,
    );
    let getters = std::array::from_fn::<_, 5, _>(|i| Prop::Getter {
        name: NAMES[i],
        get: s.root_nanbox_f64(capture(ctor.get_raw_const_ptr::<FnObject>(), 2 + i as u32)),
        enumerable: true,
        configurable: false,
    });
    payload::define_birth_properties(wrapper.get_nanbox_f64(), &getters);
    wrapper.get_nanbox_f64()
}

fn integer(v: f64) -> bool {
    js(v).is_number() && js(v).as_number() >= 0.0 && js(v).as_number().fract() == 0.0
}
fn descriptor(v: f64) -> bool {
    integer(v) && js(v).as_number() <= i32::MAX as f64
}
unsafe fn open(file: f64, opts: f64) -> f64 {
    let s = Scope::new();
    let opts = s.root_nanbox_f64(opts);
    let image = buffer(file);
    let fd = js(file).is_number();
    let original = s.root_nanbox_f64(file);
    let name = if image {
        key(":memory:")
    } else if fd {
        if !descriptor(file) {
            type_error("Expected the file descriptor to be a non-negative 32-bit integer")
        }
        key(&["fd:", &(js(file).as_number() as i32).to_string()].concat())
    } else if nullish(file) {
        key("")
    } else {
        file
    };
    sql(name);
    let name = s.root_nanbox_f64(name);
    if !nullish(opts.get_nanbox_f64())
        && (!js(opts.get_nanbox_f64()).is_pointer() || owner::callable(opts.get_nanbox_f64()))
    {
        type_error("Expected second argument to be an options object")
    }
    let has = |field: &str| {
        if nullish(opts.get_nanbox_f64()) {
            return false;
        }
        let k = key(field);
        js(object::js_object_has_property(opts.get_nanbox_f64(), k)).as_bool()
    };
    if has("readOnly") {
        type_error(r#"Misspelled option "readOnly" should be "readonly""#)
    }
    if has("memory") {
        type_error(r#"Option "memory" was removed in v7.0.0 (use ":memory:" filename instead)"#)
    }
    let text = rt::string::stable_utf8_z(name.get_nanbox_f64()).unwrap();
    let file = std::str::from_utf8(&text[..text.len() - 1])
        .unwrap()
        .trim_matches(|c: char| c == '\u{feff}' || c.is_whitespace() && c != '\u{85}');
    let memory = file.is_empty() || file == ":memory:";
    let opt = |field: &str, default: f64| {
        if has(field) {
            get(opts.get_nanbox_f64(), field)
        } else {
            default
        }
    };
    let flag = |field: &str| {
        let v = js(opt(field, bool_f64(false)));
        if !v.is_bool() {
            type_error(&message(&[
                "Expected the \"",
                field,
                "\" option to be a boolean",
            ]))
        }
        v.as_bool()
    };
    let readonly = flag("readonly");
    let must = flag("fileMustExist");
    let timeout = s.root_nanbox_f64(opt("timeout", 5000.));
    let verbose = s.root_nanbox_f64(opt("verbose", null_f64()));
    let native = s.root_nanbox_f64(opt("nativeBinding", null_f64()));
    let journal = opt("journalFd", undef());
    if readonly && memory && !image {
        type_error("In-memory/temporary databases cannot be readonly")
    }
    let timeout = timeout.get_nanbox_f64();
    if !integer(timeout) {
        type_error(r#"Expected the "timeout" option to be a positive integer"#)
    }
    if !descriptor(timeout) {
        range(r#"Option "timeout" cannot be greater than 2147483647"#)
    }
    if !nullish(verbose.get_nanbox_f64()) && !owner::callable(verbose.get_nanbox_f64()) {
        type_error(r#"Expected the "verbose" option to be a function"#)
    }
    if fd && js(journal).is_undefined() {
        type_error(
            r#"The "journalFd" option is required when opening a database from a file descriptor"#,
        )
    }
    if !fd && !js(journal).is_undefined() {
        type_error(
            r#"The "journalFd" option can only be used when opening a database from a file descriptor"#,
        )
    }
    if fd && !descriptor(journal) {
        type_error(r#"Expected the "journalFd" option to be a non-negative 32-bit integer"#)
    }
    let native = native.get_nanbox_f64();
    if !nullish(native) {
        if !js(native).is_any_string() && !js(native).is_pointer() {
            type_error(r#"Expected the "nativeBinding" option to be a string or addon object"#)
        }
        type_error("Custom nativeBinding addons are not supported")
    }
    if fd {
        type_error("File descriptor databases require the descriptor VFS")
    }
    if !memory
        && !file.starts_with("file:")
        && std::path::Path::new(file)
            .parent()
            .is_some_and(|p| !p.as_os_str().is_empty() && !p.exists())
    {
        type_error("Cannot open database because the directory does not exist")
    }
    let mut raw = ptr::null_mut();
    let mut path = String::with_capacity(file.len() + 1);
    path.push_str(file);
    path.push('\0');
    let flags = open_flags(
        readonly && !image,
        !readonly || image,
        !must && !readonly || image,
    );
    let rc = ffi::sqlite3_open_v2(path.as_ptr().cast(), &mut raw, flags, ptr::null());
    if rc != ffi::SQLITE_OK {
        if raw.is_null() {
            error::fail(
                &CStr::from_ptr(ffi::sqlite3_errstr(rc)).to_string_lossy(),
                rc,
            )
        }
        let msg = sqlite_errmsg_raw(raw);
        let code = ffi::sqlite3_extended_errcode(raw);
        finalize_and_close(raw);
        error::fail(&msg, code)
    }
    ffi::sqlite3_extended_result_codes(raw, 1);
    ffi::sqlite3_busy_timeout(raw, js(timeout).as_number() as i32);
    for config in [
        ffi::SQLITE_DBCONFIG_DEFENSIVE,
        ffi::SQLITE_DBCONFIG_ENABLE_FKEY,
        ffi::SQLITE_DBCONFIG_ENABLE_LOAD_EXTENSION,
    ] {
        ffi::sqlite3_db_config(raw, config, 1i32, ptr::null_mut::<i32>());
    }
    if image {
        deserialize(raw, original.get_nanbox_f64(), readonly);
    }
    let logger = !nullish(verbose.get_nanbox_f64());
    let db = Db {
        raw,
        live: Rc::new(Cell::new(true)),
        busy: false,
        iterators: 0,
        verbose: logger,
    };
    let core = payload::alloc_with_descriptors(
        &CORE,
        db,
        std::mem::size_of::<Db>(),
        &[
            Prop::Frozen("memory", s.root_nanbox_f64(bool_f64(memory))),
            Prop::Frozen("readonly", s.root_nanbox_f64(bool_f64(readonly))),
            Prop::Frozen("name", name),
            Prop::Getter {
                name: "open",
                get: s.root_nanbox_f64({
                    perry_runtime::fn_info!(
                        #[realm(
                            "node:better-sqlite3.Core.open.<get>",
                            spec = { name = "" }, emit = metadata,
                            kind = function, constructible = true,
                            effects = {
                                throws(fresh(TypeError.prototype));
                                returns(prim(bool))
                            }
                        )]
                        export crate::sqlite::bs3::database::is_open, 0;
                        with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                        bind body, public
                    );
                    payload::ordinary_function(public!(name), body, 0)
                }),
                enumerable: true,
                configurable: false,
            },
            Prop::Getter {
                name: "inTransaction",
                get: s.root_nanbox_f64({
                    perry_runtime::fn_info!(
                        #[realm(
                            "node:better-sqlite3.Core.inTransaction.<get>",
                            spec = { name = "" }, emit = metadata,
                            kind = function, constructible = true,
                            effects = {
                                throws(fresh(TypeError.prototype));
                                returns(prim(bool))
                            }
                        )]
                        export crate::sqlite::bs3::database::in_tx, 0;
                        with_declared(0), with_flags(perry_runtime::closure::FN_STRICT);
                        bind body, public
                    );
                    payload::ordinary_function(public!(name), body, 0)
                }),
                enumerable: true,
                configurable: false,
            },
        ],
    );
    let core = s.root_nanbox_f64(core);
    if logger {
        payload::set_callback(core.get_nanbox_f64(), &CORE, 0, verbose.get_nanbox_f64());
    }
    core.get_nanbox_f64()
}
unsafe fn deserialize(raw: *mut ffi::sqlite3, v: f64, readonly: bool) {
    let rc = rt::buffer::bytes::no_gc(|token| {
        // A branded Buffer detached after the brand check has zero visible bytes.
        let bytes = rt::buffer::bytes::bytes(v, token).unwrap_or_default();
        let n = bytes.len() as i64;
        let data = ffi::sqlite3_malloc64(n.max(1) as u64).cast::<u8>();
        if data.is_null() {
            return ffi::SQLITE_NOMEM;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        let flags = ffi::SQLITE_DESERIALIZE_FREEONCLOSE
            | if readonly {
                ffi::SQLITE_DESERIALIZE_READONLY
            } else {
                ffi::SQLITE_DESERIALIZE_RESIZEABLE
            };
        ffi::sqlite3_deserialize(raw, c"main".as_ptr(), data, n, n, flags)
    });
    if rc != ffi::SQLITE_OK {
        let message = sqlite_errmsg_raw(raw);
        finalize_and_close(raw);
        error::fail(&message, rc)
    }
}
extern "C" fn is_open(_: *const FnObject, t: JsThis) -> f64 {
    bool_f64(unsafe { db(t.as_f64()).live.get() })
}
extern "C" fn in_tx(_: *const FnObject, t: JsThis) -> f64 {
    unsafe {
        let db = db(t.as_f64());
        bool_f64(db.live.get() && ffi::sqlite3_get_autocommit(db.raw) == 0)
    }
}
extern "C" fn core_close(_: *const FnObject, t: JsThis) -> f64 {
    let db = unsafe { db(t.as_f64()) };
    db.idle(true);
    db.close();
    undef()
}
#[unsafe(no_mangle)]
extern "C" fn ps_bs3_core_prepare(
    c: *const FnObject,
    t: JsThis,
    source: f64,
    wrapper: f64,
    pragma: f64,
    explain: f64,
) -> f64 {
    sql(source);
    if !js(wrapper).is_pointer() {
        type_error("Expected second argument to be an object")
    }
    if !js(pragma).is_bool() {
        type_error("Expected third argument to be a boolean")
    }
    if !js(explain).is_bool() {
        type_error("Expected fourth argument to be a boolean")
    }
    unsafe {
        statement::compile(
            capture(c, 0),
            t.as_f64(),
            source,
            wrapper,
            js(pragma).as_bool(),
            js(explain).as_bool(),
        )
    }
}

pub(super) unsafe fn log(link: payload::OwnerLink, stmt: *mut ffi::sqlite3_stmt) -> bool {
    let text = key(&expanded_sql_of(stmt));
    payload::call_callback(link, 0, &[text]).is_ok()
}
pub(super) fn finish(owner: &Root<'_>, guard: payload::NativeCallGuard) {
    unsafe {
        db(owner.get_nanbox_f64()).busy = false;
    }
    match guard.finish() {
        Ok(()) => (),
        Err(payload::CallEnd::Threw(err)) => rt::exception::throw_open(err),
        Err(payload::CallEnd::Closed) => closed(),
    }
}
extern "C" fn core_exec(_: *const FnObject, t: JsThis, source: f64) -> f64 {
    unsafe {
        let db = db(t.as_f64());
        sql(source);
        db.available(true);
        let scope = Scope::new();
        let owner = scope.root_nanbox_f64(t.as_f64());
        let text = rt::string::stable_utf8_z(source).unwrap();
        let guard = payload::enter(t.as_f64(), &CORE).unwrap();
        let raw = db.raw;
        let verbose = db.verbose;
        db.busy = true;
        let mut tail = text.as_ptr().cast();
        let status = loop {
            let mut vm = ptr::null_mut();
            let rc = ffi::sqlite3_prepare_v2(raw, tail, -1, &mut vm, &mut tail);
            if vm.is_null() {
                break rc;
            }
            if verbose && !log(guard.owner_link(), vm) {
                ffi::sqlite3_finalize(vm);
                break ffi::SQLITE_ABORT;
            }
            while ffi::sqlite3_step(vm) == ffi::SQLITE_ROW {}
            let rc = ffi::sqlite3_finalize(vm);
            if rc != ffi::SQLITE_OK {
                break rc;
            }
        };
        drop(text);
        finish(&owner, guard);
        if status != ffi::SQLITE_OK {
            error::raise(raw)
        }
        undef()
    }
}

extern "C" fn core_ctor(_: *const FnObject, _: JsThis) -> f64 {
    type_error("Illegal constructor")
}
