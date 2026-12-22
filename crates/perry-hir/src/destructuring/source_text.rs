//! The TypeError of an object pattern whose source is `null` or `undefined`,
//! worded as V8 words it.
//!
//! V8 names the first property the pattern reads and the source expression
//! (`Cannot destructure property 'n' of 'obj.x' as it is undefined.`), or only
//! the source when the pattern reads no plain property first. It falls back to
//! the text of an ordinary property read (`Cannot read properties of null
//! (reading 'n')`) where its call-site printer cannot tie the read to the
//! pattern: a default value or a member target on that first property, and a
//! nested pattern without a default. Node 26 is the oracle for each rule.
//!
//! The check carries one string, and the runtime builds the message from it
//! only when it throws (`js_require_object_coercible_at`):
//! - `<property>\x01<source>`, either part possibly empty. An empty source is a
//!   function argument, which has no expression; V8 prints its value.
//! - `<property>` alone for the read wording; empty when no property is known.
//!
//! `\x02` escapes the NUL that ends the string, the separator and itself, and
//! alone it is the property `''`.

use swc_ecma_ast as ast;

use crate::lower::call_site_text::render_pattern_source;

const SEPARATOR: char = '\x01';
const ESCAPE: char = '\x02';

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\0' => out.extend([ESCAPE, '0']),
            SEPARATOR => out.extend([ESCAPE, '1']),
            ESCAPE => out.extend([ESCAPE, '2']),
            _ => out.push(c),
        }
    }
    out
}

fn escape_property(key: &str) -> String {
    if key.is_empty() {
        return ESCAPE.to_string();
    }
    escape(key)
}

/// What V8 calls the value an object pattern takes apart.
pub(crate) enum PatternSource {
    Named(String),
    /// The value of a property (`None`: a computed one) of a named source, for
    /// a nested pattern without a default.
    Property {
        key: Option<String>,
        of: String,
    },
    Unnamed,
}

impl PatternSource {
    pub(crate) fn of(source: &ast::Expr) -> Self {
        PatternSource::Named(render_pattern_source(source))
    }

    pub(crate) fn argument() -> Self {
        PatternSource::Named(String::new())
    }

    /// The source of a parameter that has a default, passed or not.
    pub(crate) fn argument_or_default() -> Self {
        PatternSource::Named("(intermediate value)".repeat(3))
    }

    /// The source of the pattern under `key` of a pattern with this source.
    pub(super) fn property(&self, key: &ast::PropName) -> Self {
        match self {
            PatternSource::Named(of) => PatternSource::Property {
                key: static_key(key),
                of: of.clone(),
            },
            _ => PatternSource::Unnamed,
        }
    }

    /// The check's string for `pattern` with this source.
    pub(super) fn nullish_text(&self, pattern: &ast::ObjectPat) -> String {
        let read = match pattern.props.first() {
            Some(ast::ObjectPatProp::KeyValue(prop)) => {
                static_key(&prop.key).map(|key| (key, FirstRead::of_target(&prop.value)))
            }
            Some(ast::ObjectPatProp::Assign(prop)) => Some((
                prop.key.sym.to_string(),
                match prop.value {
                    Some(_) => FirstRead::Plain,
                    None => FirstRead::Tied,
                },
            )),
            Some(ast::ObjectPatProp::Rest(_)) | None => None,
        };
        let Some((key, read)) = read else {
            let rest = matches!(pattern.props.first(), Some(ast::ObjectPatProp::Rest(_)));
            return match self {
                PatternSource::Named(of) => format!("{SEPARATOR}{}", escape(of)),
                PatternSource::Property { key, of } if !rest => {
                    let key = key.as_deref().map(escape_property).unwrap_or_default();
                    format!("{key}{SEPARATOR}{}", escape(of))
                }
                _ => String::new(),
            };
        };
        let key = escape_property(&key);
        match (read, self) {
            (FirstRead::PatternDefault(source), _) => {
                format!("{key}{SEPARATOR}{}", escape(&source))
            }
            (FirstRead::Tied, PatternSource::Named(of)) => {
                format!("{key}{SEPARATOR}{}", escape(of))
            }
            _ => key,
        }
    }

    /// Whether an assignment pattern needs the check. Without it the first
    /// property read throws by itself, with the read wording.
    pub(super) fn assignment_needs_check(&self, pattern: &ast::ObjectPat) -> bool {
        let text = self.nullish_text(pattern);
        text.is_empty() || text.contains(SEPARATOR)
    }
}

/// How V8 words the failure of a pattern's first, statically named read.
enum FirstRead {
    /// Names the pattern's source.
    Tied,
    /// Names the default of the nested pattern the property goes to.
    PatternDefault(String),
    /// Worded as an ordinary property read.
    Plain,
}

impl FirstRead {
    fn of_target(target: &ast::Pat) -> Self {
        match target {
            ast::Pat::Assign(assign) => match &*assign.left {
                ast::Pat::Object(_) | ast::Pat::Array(_) => {
                    FirstRead::PatternDefault(render_pattern_source(&assign.right))
                }
                _ => FirstRead::Plain,
            },
            ast::Pat::Expr(target) => match crate::lower::unwrap_transparent(target) {
                ast::Expr::Ident(_) => FirstRead::Tied,
                _ => FirstRead::Plain,
            },
            _ => FirstRead::Tied,
        }
    }
}

fn static_key(key: &ast::PropName) -> Option<String> {
    Some(match key {
        ast::PropName::Ident(name) => name.sym.to_string(),
        ast::PropName::Str(name) => name.value.to_string_lossy().into_owned(),
        ast::PropName::Num(number) => crate::number::js_number_to_string(number.value),
        ast::PropName::BigInt(number) => number.value.to_string(),
        ast::PropName::Computed(_) => return None,
    })
}

/// The right-hand side of a destructuring assignment.
pub(crate) struct AssignmentSource {
    pub(super) name: PatternSource,
    /// Whether it can be `null` or `undefined`: not when it creates its value.
    pub(super) may_be_nullish: bool,
}

impl AssignmentSource {
    pub(crate) fn of(source: &ast::Expr) -> Self {
        let creates_value = matches!(
            crate::lower::unwrap_transparent(source),
            ast::Expr::Object(_)
                | ast::Expr::Array(_)
                | ast::Expr::Arrow(_)
                | ast::Expr::Fn(_)
                | ast::Expr::Class(_)
                | ast::Expr::New(_)
                | ast::Expr::Tpl(_)
        );
        AssignmentSource {
            name: PatternSource::of(source),
            may_be_nullish: !creates_value,
        }
    }
}

#[cfg(test)]
#[path = "source_text_tests.rs"]
mod tests;
