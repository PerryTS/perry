//! Calls of a builtin export whose implementation this program does not link.
//!
//! `crypto`, `zlib`, `net` and others live outside this crate, and only some
//! forms of a load link them: a name computed at run time links nothing. The
//! exports are functions all the same, so that a program can test for them; a
//! call of one throws here. It returned `undefined`, and a program that made
//! ids with `crypto.randomUUID()` gave each of them the same value.
use crate::value::TAG_UNDEFINED;

/// Settings of a module: their call returns `undefined` in Node too, and
/// without the implementation there is nothing to set.
fn is_setting(module: &str, method: &str) -> bool {
    matches!(
        (module, method),
        ("events", "setMaxListeners")
            | (
                "net",
                "setDefaultAutoSelectFamily" | "setDefaultAutoSelectFamilyAttemptTimeout"
            )
    )
}

/// The answer to a call of `module.method` that found no provider: throws for
/// an export of `module`, and gives `undefined` for a setting or any other name.
#[cold]
#[inline(never)]
pub(crate) fn missing_provider(module: &str, method: &str) -> f64 {
    crate::object::class_handles::handle_method_result(missing_export(module, method))
}

/// [`missing_provider`] for a dispatch function: a name that is no export (a
/// provider's internal entry, a name the module lacks) ran no method. A method
/// of an export is named by its path (`Certificate.verifySpkac`,
/// `crypto.subtle`).
#[cold]
#[inline(never)]
pub(super) fn missing_export(module: &str, method: &str) -> f64 {
    if is_setting(module, method) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // `crypto.subtle` + `digest`: the export of `crypto` is `subtle`.
    let (base, export) = match module.split_once('.') {
        Some(path) => path,
        None => (module, method.split('.').next().unwrap_or(method)),
    };
    if base == module
        && !crate::object::native_module::is_native_module_callable_export(module, export)
    {
        return super::NOT_RUN;
    }
    let message = [
        module,
        ".",
        method,
        " is not linked into this program. Import it by name: import { ",
        export,
        " } from \"node:",
        base,
        "\"",
    ]
    .concat();
    crate::fs::validate::throw_error_with_code(&message, "ERR_BUILTIN_NOT_LINKED")
}

/// `readline.createInterface` called as a value. Its implementation returns a
/// handle whose methods only the compiler can bind, so linking it is not enough.
#[cold]
#[inline(never)]
pub(crate) fn readline_interface_as_a_value() -> f64 {
    crate::fs::validate::throw_error_with_code(
        "readline.createInterface is not available in this form. Use: \
         import { createInterface } from \"node:readline\"; createInterface(...)",
        "ERR_BUILTIN_NOT_LINKED",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exception::catch_thrown;
    use crate::value::JSValue;

    /// The message `call` throws.
    fn thrown(call: impl FnOnce() -> f64) -> String {
        let error = catch_thrown(call).expect_err("a call without a provider throws");
        let error = crate::value::js_nanbox_get_pointer(error.value());
        let message = crate::error::js_error_get_message(error as *mut crate::error::ErrorHeader);
        unsafe { crate::exception::string_header_to_string(message) }
    }

    #[test]
    fn a_call_without_a_provider_names_the_module() {
        for (module, method, message) in [
            (
                "crypto",
                "randomUUID",
                "import { randomUUID } from \"node:crypto\"",
            ),
            ("zlib", "Gzip", "import { Gzip } from \"node:zlib\""),
            ("net", "Server.init", "import { Server } from \"node:net\""),
            (
                "crypto.subtle",
                "digest",
                "import { subtle } from \"node:crypto\"",
            ),
            (
                "crypto.Certificate",
                "verifySpkac",
                "import { Certificate } from \"node:crypto\"",
            ),
            (
                "dgram",
                "createSocket",
                "import { createSocket } from \"node:dgram\"",
            ),
        ] {
            assert_eq!(
                thrown(|| missing_provider(module, method)),
                format!(
                    "{module}.{method} is not linked into this program. Import it by name: {message}"
                )
            );
        }
    }

    #[test]
    fn create_interface_as_a_value_names_the_direct_call() {
        assert_eq!(
            thrown(readline_interface_as_a_value),
            "readline.createInterface is not available in this form. Use: \
             import { createInterface } from \"node:readline\"; createInterface(...)"
        );
    }

    #[test]
    fn a_name_that_is_no_export_gives_undefined() {
        for (module, name) in [
            ("crypto", "__adopt_hash_prototype"),
            ("zlib", "noSuchExport"),
        ] {
            let value = missing_provider(module, name);
            assert!(JSValue::from_bits(value.to_bits()).is_undefined(), "{name}");
            let result = missing_export(module, name).to_bits();
            assert_eq!(result, perry_abi::HANDLE_METHOD_NOT_RUN, "{name}");
        }
    }
    #[test]
    fn a_setting_gives_undefined_as_in_node() {
        for (module, name) in [
            ("events", "setMaxListeners"),
            ("net", "setDefaultAutoSelectFamily"),
            ("net", "setDefaultAutoSelectFamilyAttemptTimeout"),
        ] {
            assert_eq!(missing_provider(module, name).to_bits(), TAG_UNDEFINED);
        }
        // `setFips` changes something only for a true value.
        let set = |value: f64| {
            catch_thrown(|| unsafe {
                crate::object::native_module_crypto_random::stdlib_crypto_call("setFips", &value, 1)
            })
        };
        for off in [0.0, f64::from_bits(crate::value::TAG_FALSE)] {
            assert_eq!(set(off).map(f64::to_bits).ok(), Some(TAG_UNDEFINED));
        }
        assert!(set(f64::from_bits(crate::value::TAG_TRUE)).is_err());
    }
}
