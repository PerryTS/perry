use super::*;

pub(super) fn constructor() -> f64 {
    let base = object::builtin_constructor_value("Error");
    let proto = boxed(perry_runtime::realm_decl! {
        birth perry_runtime::object::js_object_alloc(0, 2);
        realm {
            "node:better-sqlite3.SqliteError.prototype", extends = Error.prototype,
            members = {
                constructor;
                name = "SqliteError", attrs = writable | configurable;
            };
        }
    });
    object::js_object_set_prototype_of(proto, get(base, "prototype"));
    let ctor = payload::ordinary_function(
        "SqliteError",
        perry_runtime::fn_info!(
            #[realm(
                "node:better-sqlite3.SqliteError",
                kind = constructor, extends = Error,
                effects = {
                    coerce(arg(0), ToPrimitive);
                    throws(fresh(TypeError.prototype));
                    returns(fresh("node:better-sqlite3.SqliteError.prototype",
                        fields = {message: prim(str), code: arg(1)}))
                }
            )]
            export crate::sqlite::bs3::error::new_error, 2;
            with_declared(2), with_flags(perry_runtime::closure::FN_STRICT)
        ),
        2,
    );
    owner::class_prototype(ctor, proto, false);
    object::js_object_set_prototype_of(ctor, base);
    owner::data(proto, "name", key("SqliteError"), false);
    ctor
}
extern "C" fn new_error(c: *const FnObject, this: JsThis, msg: f64, code: f64) -> f64 {
    if !owner::constructing(c) {
        type_error("Class constructor SqliteError cannot be invoked without 'new'")
    }
    if !js(code).is_any_string() {
        type_error("Expected second argument to be a string")
    }
    let s = Scope::new();
    let code = s.root_nanbox_f64(code);
    let this = s.root_nanbox_f64(this.as_f64());
    let msg = s.root_nanbox_f64(msg);
    let empty = key("");
    let text = unsafe { rt::value::js_dynamic_string_or_number_add(empty, msg.get_nanbox_f64()) };
    unsafe {
        object::js_error_subclass_default_init(this.get_nanbox_f64(), text);
    }
    owner::data(this.get_nanbox_f64(), "code", code.get_nanbox_f64(), true);
    this.get_nanbox_f64()
}

pub(super) unsafe fn raise(db: *mut ffi::sqlite3) -> ! {
    fail(&sqlite_errmsg_raw(db), ffi::sqlite3_extended_errcode(db))
}
pub(super) fn fail(msg: &str, code: c_int) -> ! {
    let scope = Scope::new();
    let ctor = scope.root_nanbox_f64(database::error_class());
    let msg = scope.root_nanbox_f64(key(msg));
    let code = key(&symbolic(code));
    let err = construct(ctor.get_nanbox_f64(), &[msg.get_nanbox_f64(), code]);
    rt::exception::throw_open(err)
}
fn symbolic(code: c_int) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    macro_rules! codes {
        ($($code:ident),*) => {
            match code {
                $(ffi::$code => Cow::Borrowed(owner_text!(stringify!($code))),)*
                _ => Cow::Owned(message(&["UNKNOWN_SQLITE_ERROR_", &code.to_string()])),
            }
        };
    }
    codes!(
        SQLITE_OK,
        SQLITE_ERROR,
        SQLITE_INTERNAL,
        SQLITE_PERM,
        SQLITE_ABORT,
        SQLITE_BUSY,
        SQLITE_LOCKED,
        SQLITE_NOMEM,
        SQLITE_READONLY,
        SQLITE_INTERRUPT,
        SQLITE_IOERR,
        SQLITE_CORRUPT,
        SQLITE_NOTFOUND,
        SQLITE_FULL,
        SQLITE_CANTOPEN,
        SQLITE_PROTOCOL,
        SQLITE_EMPTY,
        SQLITE_SCHEMA,
        SQLITE_TOOBIG,
        SQLITE_CONSTRAINT,
        SQLITE_MISMATCH,
        SQLITE_MISUSE,
        SQLITE_NOLFS,
        SQLITE_AUTH,
        SQLITE_FORMAT,
        SQLITE_RANGE,
        SQLITE_NOTADB,
        SQLITE_NOTICE,
        SQLITE_WARNING,
        SQLITE_ROW,
        SQLITE_DONE,
        SQLITE_ERROR_MISSING_COLLSEQ,
        SQLITE_ERROR_RETRY,
        SQLITE_ERROR_SNAPSHOT,
        SQLITE_IOERR_READ,
        SQLITE_IOERR_SHORT_READ,
        SQLITE_IOERR_WRITE,
        SQLITE_IOERR_FSYNC,
        SQLITE_IOERR_DIR_FSYNC,
        SQLITE_IOERR_TRUNCATE,
        SQLITE_IOERR_FSTAT,
        SQLITE_IOERR_UNLOCK,
        SQLITE_IOERR_RDLOCK,
        SQLITE_IOERR_DELETE,
        SQLITE_IOERR_BLOCKED,
        SQLITE_IOERR_NOMEM,
        SQLITE_IOERR_ACCESS,
        SQLITE_IOERR_CHECKRESERVEDLOCK,
        SQLITE_IOERR_LOCK,
        SQLITE_IOERR_CLOSE,
        SQLITE_IOERR_DIR_CLOSE,
        SQLITE_IOERR_SHMOPEN,
        SQLITE_IOERR_SHMSIZE,
        SQLITE_IOERR_SHMLOCK,
        SQLITE_IOERR_SHMMAP,
        SQLITE_IOERR_SEEK,
        SQLITE_IOERR_DELETE_NOENT,
        SQLITE_IOERR_MMAP,
        SQLITE_IOERR_GETTEMPPATH,
        SQLITE_IOERR_CONVPATH,
        SQLITE_IOERR_VNODE,
        SQLITE_IOERR_AUTH,
        SQLITE_IOERR_BEGIN_ATOMIC,
        SQLITE_IOERR_COMMIT_ATOMIC,
        SQLITE_IOERR_ROLLBACK_ATOMIC,
        SQLITE_IOERR_DATA,
        SQLITE_IOERR_CORRUPTFS,
        SQLITE_IOERR_IN_PAGE,
        SQLITE_LOCKED_SHAREDCACHE,
        SQLITE_LOCKED_VTAB,
        SQLITE_BUSY_RECOVERY,
        SQLITE_BUSY_SNAPSHOT,
        SQLITE_CANTOPEN_NOTEMPDIR,
        SQLITE_CANTOPEN_ISDIR,
        SQLITE_CANTOPEN_FULLPATH,
        SQLITE_CANTOPEN_CONVPATH,
        SQLITE_CANTOPEN_DIRTYWAL,
        SQLITE_CANTOPEN_SYMLINK,
        SQLITE_CORRUPT_VTAB,
        SQLITE_CORRUPT_SEQUENCE,
        SQLITE_CORRUPT_INDEX,
        SQLITE_READONLY_RECOVERY,
        SQLITE_READONLY_CANTLOCK,
        SQLITE_READONLY_ROLLBACK,
        SQLITE_READONLY_DBMOVED,
        SQLITE_READONLY_CANTINIT,
        SQLITE_READONLY_DIRECTORY,
        SQLITE_ABORT_ROLLBACK,
        SQLITE_CONSTRAINT_CHECK,
        SQLITE_CONSTRAINT_COMMITHOOK,
        SQLITE_CONSTRAINT_FOREIGNKEY,
        SQLITE_CONSTRAINT_FUNCTION,
        SQLITE_CONSTRAINT_NOTNULL,
        SQLITE_CONSTRAINT_PRIMARYKEY,
        SQLITE_CONSTRAINT_TRIGGER,
        SQLITE_CONSTRAINT_UNIQUE,
        SQLITE_CONSTRAINT_VTAB,
        SQLITE_CONSTRAINT_ROWID,
        SQLITE_CONSTRAINT_PINNED,
        SQLITE_CONSTRAINT_DATATYPE,
        SQLITE_NOTICE_RECOVER_WAL,
        SQLITE_NOTICE_RECOVER_ROLLBACK,
        SQLITE_NOTICE_RBU,
        SQLITE_WARNING_AUTOINDEX,
        SQLITE_AUTH_USER,
        SQLITE_OK_LOAD_PERMANENTLY,
        SQLITE_OK_SYMLINK
    )
}
