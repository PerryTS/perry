//! The symbol of a `declare function` that the `--target web-runtime` host implements.
//!
//! The driver binds the declared name to [`symbol`]; the declaration's attributes make
//! wasm-ld import it as `ffi.<name>`. Every word crosses as an `i64`, which no engine
//! canonicalises the way it may an `f64` NaN.

const PREFIX: &str = "__perry_web_ffi_";

pub fn symbol(name: &str, arity: usize) -> String {
    format!("{PREFIX}{arity}_{name}")
}

/// `(arity, import name)` of a [`symbol`].
pub(crate) fn parse(symbol: &str) -> Option<(usize, &str)> {
    let (arity, name) = symbol.strip_prefix(PREFIX)?.split_once('_')?;
    Some((arity.parse().ok()?, name))
}

pub(crate) fn declaration_attrs(symbol: &str) -> Option<String> {
    let (_, name) = parse(symbol)?;
    Some(format!(
        r#" "wasm-import-module"="ffi" "wasm-import-name"="{name}""#
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_symbol_keeps_its_arity_and_name() {
        let symbol = super::symbol("bloom_draw_rect", 8);
        assert_eq!(super::parse(&symbol), Some((8, "bloom_draw_rect")));
        assert_eq!(super::parse("bloom_draw_rect"), None);
    }
}
