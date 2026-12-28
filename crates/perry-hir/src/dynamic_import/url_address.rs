//! `import()` addresses written as `new URL("<relative path>", <base>)`.

use crate::ir::Expr;

/// The relative path and the base of `import(new URL("<path>", <base>))`, also
/// spelled with `.href` or `String(...)`. Such an address names a file whatever
/// the base computes to: it is always the text of a URL, so it can never name a
/// builtin module or a package. A URL held in a variable is not one of these,
/// because the program can rewrite its parts before the import.
pub fn import_url_address(arg: &Expr) -> Option<(&str, &Expr)> {
    let mut arg = crate::tdz_check::without_checks(arg);
    loop {
        arg = match arg {
            Expr::StringCoerce(value) => value,
            Expr::PropertyGet {
                object, property, ..
            } if property == "href" => object,
            Expr::UrlNew {
                url,
                base: Some(base),
            } => {
                return match url.as_ref() {
                    Expr::String(path) => Some((path, crate::tdz_check::without_checks(base))),
                    _ => None,
                };
            }
            _ => return None,
        };
    }
}
