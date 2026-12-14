//! The symbols of a `declare function` that the `--target web-runtime` host implements.
//!
//! The driver binds the declared name to its [`alias`]. Each call declares the
//! [`symbol`] of its argument count, so the host gets exactly what the program wrote,
//! and the declaration's attributes make wasm-ld import it as `ffi.<name>`. Every word
//! crosses as an `i64`, which no engine canonicalises the way it may an `f64` NaN.

const ALIAS: &str = "__perry_web_ffi.";
const PREFIX: &str = "__perry_web_ffi_";

pub fn alias(name: &str) -> String {
    format!("{ALIAS}{name}")
}

/// The import name of an [`alias`].
pub(crate) fn parse_alias(alias: &str) -> Option<&str> {
    alias.strip_prefix(ALIAS)
}

pub(crate) fn symbol(name: &str, arity: usize) -> String {
    format!("{PREFIX}{arity}_{name}")
}

pub(crate) fn declaration_attrs(symbol: &str) -> Option<String> {
    let (_, name) = symbol.strip_prefix(PREFIX)?.split_once('_')?;
    Some(format!(
        r#" "wasm-import-module"="ffi" "wasm-import-name"="{name}""#
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_arity_of_a_name_imports_the_same_function() {
        for arity in [0, 8] {
            let attrs = super::declaration_attrs(&super::symbol("bloom_draw_rect", arity));
            assert!(attrs
                .unwrap()
                .ends_with(r#""wasm-import-name"="bloom_draw_rect""#));
        }
        assert_eq!(super::parse_alias(&super::alias("a_b")), Some("a_b"));
        assert_eq!(super::declaration_attrs("bloom_draw_rect"), None);
    }
}
