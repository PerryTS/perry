use super::*;

unsafe fn value(stmt: *mut ffi::sqlite3_stmt, index: c_int, v: f64) {
    let arg = js(v);
    let status = if nullish(v) {
        ffi::sqlite3_bind_null(stmt, index)
    } else if arg.is_number() {
        ffi::sqlite3_bind_double(stmt, index, arg.as_number())
    } else if arg.is_bigint() {
        let Some(n) = bigint_to_i64(arg.as_bigint_ptr()) else {
            too_big()
        };
        ffi::sqlite3_bind_int64(stmt, index, n)
    } else if arg.is_any_string() {
        let text = rt::string::stable_utf8_z(v).unwrap();
        ffi::sqlite3_bind_text(
            stmt,
            index,
            text.as_ptr().cast(),
            (text.len() - 1).try_into().unwrap_or_else(|_| too_big()),
            ffi::SQLITE_TRANSIENT(),
        )
    } else if buffer(v) {
        rt::buffer::bytes::no_gc(|token| {
            // A branded Buffer detached after the brand check has zero visible bytes.
            let bytes = rt::buffer::bytes::bytes(v, token).unwrap_or_default();
            if bytes.is_empty() {
                ffi::sqlite3_bind_zeroblob(stmt, index, 0)
            } else {
                ffi::sqlite3_bind_blob(
                    stmt,
                    index,
                    bytes.as_ptr().cast(),
                    bytes.len().try_into().unwrap_or_else(|_| too_big()),
                    ffi::SQLITE_TRANSIENT(),
                )
            }
        })
    } else {
        type_error("SQLite3 can only bind numbers, strings, bigints, buffers, and null")
    };
    match status {
        ffi::SQLITE_OK => (),
        ffi::SQLITE_TOOBIG => too_big(),
        ffi::SQLITE_RANGE => range("Too many parameter values were provided"),
        _ => error::raise(ffi::sqlite3_db_handle(stmt)),
    }
}
fn too_big() -> ! {
    range("The bound string, buffer, or bigint is too big")
}

unsafe fn plain(o: f64) -> bool {
    let proto = object::js_object_get_prototype_of(o);
    js(proto).is_null() || js(object::js_object_get_prototype_of(proto)).is_null()
}
pub(super) unsafe fn apply(stmt: *mut ffi::sqlite3_stmt, args: &Root<'_>, bound: bool) {
    let argc = length(args.get_nanbox_f64());
    if bound {
        if argc != 0 {
            type_error("This statement already has bound parameters")
        }
        return;
    }
    let count = ffi::sqlite3_bind_parameter_count(stmt);
    let name = |i| ffi::sqlite3_bind_parameter_name(stmt, i);
    let named = || (1..=count).any(|i| !name(i).is_null());
    let mut index = 0;
    let mut positional = |v| {
        index += 1;
        while !name(index).is_null() {
            index += 1;
        }
        value(stmt, index, v)
    };
    let mut object_seen = false;
    let mut total = 0;
    for i in 0..argc {
        let s = Scope::new();
        let arg = s.root_nanbox_f64(at(args.get_nanbox_f64(), i));
        if js(rt::array::js_array_is_array(arg.get_nanbox_f64())).as_bool() {
            let len = js(get(arg.get_nanbox_f64(), "length")).as_number() as u32;
            for j in 0..len {
                positional(owner::get_key(arg.get_nanbox_f64(), j as f64));
                total += 1;
            }
            continue;
        }
        if js(arg.get_nanbox_f64()).is_pointer() && !buffer(arg.get_nanbox_f64()) {
            if plain(arg.get_nanbox_f64()) {
                if object_seen {
                    type_error("You cannot specify named parameters in two different objects")
                }
                object_seen = true;
                for j in 1..=count {
                    let ptr = name(j);
                    if ptr.is_null() {
                        continue;
                    }
                    let name = CStr::from_ptr(ptr.add(1)).to_string_lossy();
                    let k = s.root_nanbox_f64(key(&name));
                    if !js(object::js_object_has_own(
                        arg.get_nanbox_f64(),
                        k.get_nanbox_f64(),
                    ))
                    .as_bool()
                    {
                        range(&message(&["Missing named parameter \"", &name, "\""]))
                    }
                    value(
                        stmt,
                        j,
                        owner::get_key(arg.get_nanbox_f64(), k.get_nanbox_f64()),
                    );
                    total += 1;
                }
                continue;
            }
            if named() {
                type_error("Named parameters can only be passed within plain objects")
            }
        }
        positional(arg.get_nanbox_f64());
        total += 1;
    }
    if total < count {
        if !object_seen && named() {
            type_error("Missing named parameters")
        }
        range("Too few parameter values were provided")
    }
}
