//! Top-level `class` hoisting and `module.exports = class …` rewrite passes.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::top_level::{LiteralConst, TopLevel};

/// Issue #665 (fifth pass): rewrite the leaf-file shape
/// `module.exports = class Name { ... };` into declaration form
/// `class Name { ... }\nmodule.exports = Name;` so the class hoist and
/// `extract_single_module_exports_assignment` can surface the class as a
/// module-scope binding. Without this, the leaf shape
/// (rate-limiter-flexible/lib/RateLimiterAbstract.js) leaves `_cjs` as the
/// module's default, and `super(opts)` calls from child classes silently skip
/// the parent constructor.
///
/// `top`: [`TopLevel::of`] the source. `None` when the source has no such
/// statement ([`TopLevel::default_class`]), when it replaces `module.exports`
/// in another top-level statement too (the last one wins, so the runtime
/// value decides), or when the name of the class, which only its own body sees
/// in the original, already means something else in the module.
pub(super) fn rewrite_module_exports_class_expression(
    source: &str,
    top: &TopLevel,
) -> Option<String> {
    let default = top.default_class.as_ref()?;
    let name = default.name.as_deref().unwrap_or("__perry_cjs_default__");
    if top.default_writes != 1 || top.binds(name) || top.uses_name(name) {
        return None;
    }
    let after_name = &source[default.after_name..default.class.end];
    Some(format!(
        "{}class {name}{after_name}\nmodule.exports = {name};{}",
        &source[..default.statement.start],
        &source[default.statement.end..],
    ))
}

/// Issue #652: extract top-level `class X { ... }` declarations from the CJS
/// source so they can be hoisted OUT of the wrapping IIFE. Returns:
///   - the extracted class block (joined with newlines, empty if none)
///   - the list of class names extracted
///   - the source with the class blocks replaced by blank lines (preserves
///     line numbers for diagnostics)
#[cfg(test)]
pub fn extract_top_level_class_decls(source: &str) -> (String, Vec<String>, String) {
    let exported_names = super::extract_exports::extract_exports_from_source(source);
    let top = TopLevel::of(source, std::path::Path::new("source.cjs")).unwrap_or_default();
    let (block, names, rest, _) =
        extract_top_level_class_decls_with_exports(source, &top, &exported_names, &[], &[], true);
    (block, names, rest)
}

/// Move out of the factory every class that means the same at module scope.
///
/// A class stays when it reads a binding of the factory: at module scope the
/// name would be unbound, or mean something else. It also stays when its
/// definition itself runs code ([`ClassDecl::fixed`](super::top_level::ClassDecl)). Four kinds of binding do
/// not keep their reader, because the module scope has them with the same
/// value:
///   - a class that hoists itself;
///   - a function declaration that is only ever called and reads nothing that
///     stays (#6585): it is copied, the original stays in the factory;
///   - a literal `const` ([`literal_copies`]): it is copied too;
///   - an alias of a `require` whose declaration the wrap replaces with an
///     import binding.
///
/// `top`: [`TopLevel::of`] the source. `exported_names`:
/// `extract_exports_from_source(source)`, which the caller already computed
/// for its own use. `kept_aliases`: `require` aliases that stay in the body,
/// also those declared in a block. `surfaced_aliases`: the name and the
/// statement of each alias that is an import binding at module scope. `copies`: whether functions and consts may
/// be copied; the flat emission, whose body runs at module scope next to the
/// hoisted block, passes `false`, because a copy would declare them twice. The
/// fourth result names the literal consts the hoisted block declares.
pub(super) fn extract_top_level_class_decls_with_exports(
    source: &str,
    top: &TopLevel,
    exported_names: &[String],
    kept_aliases: &[String],
    surfaced_aliases: &[(&str, Range<usize>)],
    copies: bool,
) -> (String, Vec<String>, String, Vec<String>) {
    let readers = Readers::of(top);
    let literals: Vec<&LiteralConst> = if copies {
        literal_copies(top, &readers)
    } else {
        Vec::new()
    };
    let copied: HashSet<&str> = literals.iter().map(|l| &*l.name).collect();
    // An alias of another scope can have the name of a factory binding.
    let surfaced: HashSet<&str> = (surfaced_aliases.iter())
        .filter(|(alias, statement)| {
            let mut bound = top.bindings.iter().filter(|b| b.name == *alias);
            bound.next().is_some_and(|b| statement.contains(&b.at)) && bound.next().is_none()
        })
        .map(|(alias, _)| *alias)
        .collect();
    // Issue #5251: the preamble of the wrapper binds `exports`, `module` and
    // `require` in the factory (see `cjs_preamble` in `wrap.rs`).
    let mut stays: HashSet<&str> = ["exports", "module", "require"].into();
    stays.extend(
        (top.bindings.iter())
            .map(|binding| &*binding.name)
            .filter(|name| !copied.contains(name) && !surfaced.contains(name)),
    );
    stays.extend(kept_aliases.iter().map(String::as_str));
    let written: HashSet<&str> = top.written().collect();
    let not_only_called: HashSet<&str> = top.not_only_called().collect();
    stays.extend(
        (top.functions.iter().map(|f| f.name.as_str())).filter(|name| {
            !copies
                || not_only_called.contains(name)
                || exported_names.iter().any(|exported| exported == name)
        }),
    );
    // Its static fields would run before the statements above it.
    stays.extend(
        (top.classes.iter())
            .filter(|class| !class.fixed)
            .map(|class| class.name.as_str()),
    );
    let classes: HashSet<&str> = top.classes.iter().map(|c| &*c.name).collect();
    // A hoisted subclass would read its parent before any reassignment in the
    // wrapper, even one preceding the class.
    stays.extend(
        (top.classes.iter())
            .filter(|class| {
                (class.parent.as_deref())
                    .is_some_and(|p| classes.contains(p) && written.contains(p))
            })
            .map(|class| class.name.as_str()),
    );
    // What reads something that stays, stays: a child of a kept parent (ajv
    // `class AssignOp extends Assign`), a class that only constructs a kept
    // one, a helper that calls one.
    for (reader, _) in readers.through(stays.iter().copied().collect()) {
        stays.insert(reader);
    }

    let hoisted: Vec<_> = (top.classes.iter())
        .filter(|class| !stays.contains(&*class.name))
        .collect();
    // The copies a hoisted class reads, through other copies too.
    let functions: HashMap<&str, &Range<usize>> =
        (top.functions.iter().map(|f| (&*f.name, &f.range))).collect();
    let mut read: HashSet<&str> = HashSet::new();
    let mut ranges: Vec<&Range<usize>> = hoisted.iter().map(|class| &class.range).collect();
    while let Some(range) = ranges.pop() {
        for name in top.reads(range) {
            if read.insert(name) {
                ranges.extend(functions.get(name));
            }
        }
    }

    // The consts come first: a static field initializer runs when its class is
    // defined.
    let mut copied_const_names = Vec::new();
    let mut blocks = Vec::new();
    for literal in literals.iter().filter(|l| read.contains(&*l.name)) {
        blocks.push(format!("const {} = {};", literal.name, literal.literal));
        copied_const_names.push(literal.name.clone());
    }
    blocks.extend(
        (top.functions.iter())
            .filter(|f| read.contains(&*f.name) && !stays.contains(&*f.name))
            .map(|f| source[f.range.clone()].to_string()),
    );
    blocks.extend(hoisted.iter().map(|c| source[c.range.clone()].to_string()));

    let mut rest = source.to_string();
    // Newlines stay, for line-number stability. The `;` keeps the statements
    // around the class apart: `f()\nclass K {}\n(g)()` is no call of `f()`.
    for class in hoisted.iter().rev() {
        // The text starts with `class`.
        let mut blank = blanked(&source[class.range.clone()]);
        blank.replace_range(..1, ";");
        rest.replace_range(class.range.clone(), &blank);
    }
    let names = hoisted.iter().map(|class| class.name.clone()).collect();
    (blocks.join("\n"), names, rest, copied_const_names)
}

/// `text` as spaces, newlines kept. One space a byte, not a character: later
/// edits of the body use byte positions of the source.
pub(super) fn blanked(text: &str) -> String {
    text.bytes()
        .map(|b| if b == b'\n' { '\n' } else { ' ' })
        .collect()
}

/// R-LITCONST (CJSGAP C1): the literal consts of the factory whose module-scope
/// copy every reader may read instead. The value does not depend on which
/// evaluation of the factory runs, but the time does: K must be declared, in
/// source order, before every class and function that reads K, also through a
/// function. A class is in its temporal dead zone until its line, so no hoisted
/// class (nor a helper it calls) can run before K's line would have run in
/// Node; a function declaration is callable from the top, so one that reads K
/// must come after K too. The original stays in the factory, so the factory's
/// own early read still throws.
fn literal_copies<'a>(top: &'a TopLevel, readers: &Readers<'a>) -> Vec<&'a LiteralConst> {
    let reserved = |name: &str| {
        name.starts_with("_req_")
            || name.starts_with("__perry")
            || name.starts_with("__cjsexp_")
            || matches!(name, "_cjs" | "module" | "exports" | "require")
    };
    (top.literals.iter())
        .filter(|literal| !reserved(&literal.name))
        .filter(|literal| {
            (readers.through(vec![&literal.name])).all(|(_, start)| literal.start < start)
        })
        .collect()
}

/// Which class or function of the top level reads a name.
struct Readers<'a>(HashMap<&'a str, Vec<(&'a str, usize)>>);

impl<'a> Readers<'a> {
    fn of(top: &'a TopLevel) -> Self {
        let mut readers: HashMap<&str, Vec<(&str, usize)>> = HashMap::new();
        for (name, range) in (top.classes.iter().map(|c| (&*c.name, &c.range)))
            .chain(top.functions.iter().map(|f| (&*f.name, &f.range)))
        {
            for read in top.reads(range) {
                let of_name = readers.entry(read).or_default();
                if of_name.last() != Some(&(name, range.start)) {
                    of_name.push((name, range.start));
                }
            }
        }
        Self(readers)
    }

    /// The name and the place of everything that reads one of `names`, or
    /// reads something that does.
    fn through<'r>(
        &'r self,
        mut names: Vec<&'a str>,
    ) -> impl Iterator<Item = (&'a str, usize)> + 'r {
        let mut seen: HashSet<&str> = names.iter().copied().collect();
        let mut next: Vec<(&str, usize)> = Vec::new();
        std::iter::from_fn(move || {
            loop {
                if let Some(reader) = next.pop() {
                    if seen.insert(reader.0) {
                        names.push(reader.0);
                    }
                    return Some(reader);
                }
                next.extend(self.0.get(names.pop()?).into_iter().flatten());
            }
        })
    }
}
