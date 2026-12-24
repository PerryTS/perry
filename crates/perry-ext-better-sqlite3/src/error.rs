//! What a failed call throws, with better-sqlite3's classes and messages.
//!
//! A failure is a value until every lock and lease is released: a JS throw
//! leaves the frame, and a connection still locked there stays locked.

use perry_ffi::{alloc_string, ErrorKind, JsValue, TransientRootScope};
use rusqlite::ffi;

#[derive(Debug, PartialEq)]
pub(crate) enum Failure {
    Error(&'static str),
    Type(&'static str),
    Range(String),
    Sqlite {
        message: String,
        code: i32,
    },
    /// A value that JS threw. It is not rooted: throw it before any allocation.
    Js(f64),
}

impl Failure {
    /// Throw it. Every lock and lease is released by now.
    pub(crate) fn throw(self) -> ! {
        match self {
            Self::Error(message) => perry_ffi::throw_with_code(message, "", ErrorKind::Error),
            Self::Type(message) => perry_ffi::throw_with_code(message, "", ErrorKind::TypeError),
            // A throw runs no destructors: the message is freed before it.
            Self::Range(message) => {
                let error = perry_ffi::error_value_with_code(&message, "", ErrorKind::RangeError);
                drop(message);
                perry_ffi::throw_program_value(f64::from_bits(error.bits()))
            }
            Self::Js(value) => perry_ffi::throw_program_value(value),
            Self::Sqlite { message, code } => {
                let error = sqlite_error(&message, code);
                drop(message);
                perry_ffi::throw_program_value(error)
            }
        }
    }
}

/// An `Error` named `SqliteError` whose `code` is SQLite's own name for it.
fn sqlite_error(message: &str, code: i32) -> f64 {
    let scope = TransientRootScope::enter();
    let error = perry_ffi::error_value_with_code(message, &code_name(code), ErrorKind::Error);
    let error = scope.root_nanbox(f64::from_bits(error.bits()));
    let name = JsValue::from_string_ptr(alloc_string("SqliteError").as_raw());
    // SAFETY: both values are live, and the error is re-read after the name's birth.
    unsafe { perry_ffi::runtime_set(error.get(), b"name", f64::from_bits(name.bits())) };
    error.get()
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::SqliteFailure(error, message) => Self::Sqlite {
                message: message.unwrap_or_else(|| error.to_string()),
                code: error.extended_code.get(),
            },
            rusqlite::Error::SqlInputError { error, msg, .. } => Self::Sqlite {
                message: msg,
                code: error.extended_code.get(),
            },
            rusqlite::Error::MultipleStatement => {
                Self::Range("The supplied SQL string contains more than one statement".into())
            }
            rusqlite::Error::Empty => {
                Self::Range("The supplied SQL string contains no statements".into())
            }
            other => Self::Sqlite {
                message: other.to_string(),
                code: ffi::SQLITE_ERROR,
            },
        }
    }
}

/// `SQLITE_CONSTRAINT_UNIQUE` and so on, for an extended result code.
fn code_name(code: i32) -> String {
    macro_rules! names {
        ($($name:ident)*) => {
            match code {
                $(ffi::$name => stringify!($name).to_string(),)*
                _ => format!("UNKNOWN_SQLITE_ERROR_{code}"),
            }
        };
    }
    names! {
        SQLITE_OK
        SQLITE_ERROR
        SQLITE_INTERNAL
        SQLITE_PERM
        SQLITE_ABORT
        SQLITE_BUSY
        SQLITE_LOCKED
        SQLITE_NOMEM
        SQLITE_READONLY
        SQLITE_INTERRUPT
        SQLITE_IOERR
        SQLITE_CORRUPT
        SQLITE_NOTFOUND
        SQLITE_FULL
        SQLITE_CANTOPEN
        SQLITE_PROTOCOL
        SQLITE_EMPTY
        SQLITE_SCHEMA
        SQLITE_TOOBIG
        SQLITE_CONSTRAINT
        SQLITE_MISMATCH
        SQLITE_MISUSE
        SQLITE_NOLFS
        SQLITE_AUTH
        SQLITE_FORMAT
        SQLITE_RANGE
        SQLITE_NOTADB
        SQLITE_NOTICE
        SQLITE_WARNING
        SQLITE_ROW
        SQLITE_DONE
        SQLITE_ERROR_MISSING_COLLSEQ
        SQLITE_ERROR_RETRY
        SQLITE_ERROR_SNAPSHOT
        SQLITE_IOERR_READ
        SQLITE_IOERR_SHORT_READ
        SQLITE_IOERR_WRITE
        SQLITE_IOERR_FSYNC
        SQLITE_IOERR_DIR_FSYNC
        SQLITE_IOERR_TRUNCATE
        SQLITE_IOERR_FSTAT
        SQLITE_IOERR_UNLOCK
        SQLITE_IOERR_RDLOCK
        SQLITE_IOERR_DELETE
        SQLITE_IOERR_BLOCKED
        SQLITE_IOERR_NOMEM
        SQLITE_IOERR_ACCESS
        SQLITE_IOERR_CHECKRESERVEDLOCK
        SQLITE_IOERR_LOCK
        SQLITE_IOERR_CLOSE
        SQLITE_IOERR_DIR_CLOSE
        SQLITE_IOERR_SHMOPEN
        SQLITE_IOERR_SHMSIZE
        SQLITE_IOERR_SHMLOCK
        SQLITE_IOERR_SHMMAP
        SQLITE_IOERR_SEEK
        SQLITE_IOERR_DELETE_NOENT
        SQLITE_IOERR_MMAP
        SQLITE_IOERR_GETTEMPPATH
        SQLITE_IOERR_CONVPATH
        SQLITE_IOERR_VNODE
        SQLITE_IOERR_AUTH
        SQLITE_IOERR_BEGIN_ATOMIC
        SQLITE_IOERR_COMMIT_ATOMIC
        SQLITE_IOERR_ROLLBACK_ATOMIC
        SQLITE_IOERR_DATA
        SQLITE_IOERR_CORRUPTFS
        SQLITE_IOERR_IN_PAGE
        SQLITE_LOCKED_SHAREDCACHE
        SQLITE_LOCKED_VTAB
        SQLITE_BUSY_RECOVERY
        SQLITE_BUSY_SNAPSHOT
        SQLITE_CANTOPEN_NOTEMPDIR
        SQLITE_CANTOPEN_ISDIR
        SQLITE_CANTOPEN_FULLPATH
        SQLITE_CANTOPEN_CONVPATH
        SQLITE_CANTOPEN_DIRTYWAL
        SQLITE_CANTOPEN_SYMLINK
        SQLITE_CORRUPT_VTAB
        SQLITE_CORRUPT_SEQUENCE
        SQLITE_CORRUPT_INDEX
        SQLITE_READONLY_RECOVERY
        SQLITE_READONLY_CANTLOCK
        SQLITE_READONLY_ROLLBACK
        SQLITE_READONLY_DBMOVED
        SQLITE_READONLY_CANTINIT
        SQLITE_READONLY_DIRECTORY
        SQLITE_ABORT_ROLLBACK
        SQLITE_CONSTRAINT_CHECK
        SQLITE_CONSTRAINT_COMMITHOOK
        SQLITE_CONSTRAINT_FOREIGNKEY
        SQLITE_CONSTRAINT_FUNCTION
        SQLITE_CONSTRAINT_NOTNULL
        SQLITE_CONSTRAINT_PRIMARYKEY
        SQLITE_CONSTRAINT_TRIGGER
        SQLITE_CONSTRAINT_UNIQUE
        SQLITE_CONSTRAINT_VTAB
        SQLITE_CONSTRAINT_ROWID
        SQLITE_CONSTRAINT_PINNED
        SQLITE_CONSTRAINT_DATATYPE
        SQLITE_NOTICE_RECOVER_WAL
        SQLITE_NOTICE_RECOVER_ROLLBACK
        SQLITE_NOTICE_RBU
        SQLITE_WARNING_AUTOINDEX
        SQLITE_AUTH_USER
        SQLITE_OK_LOAD_PERMANENTLY
        SQLITE_OK_SYMLINK
    }
}
