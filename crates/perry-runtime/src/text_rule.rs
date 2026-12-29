//! `perry.permissions` at run time: which program texts may become code.
//!
//! The compiler reads the source of a limited package and refuses a computed
//! text given to `eval` or `Function`. A constructor reached through a value
//! shows itself only when it is called, so the value checks its text here.
//! It runs a text that
//!
//! - the compiler has read and that needs no permission, or
//! - comes from a marked call: one in a file that may do everything
//!   (`perry-hir/src/text_marks.rs`), or one that the interpreter runs under
//!   the name `Function`.
//!
//! A direct `eval(...)` or `Function(...)` does not go through the value and
//! was judged by the compiler. Without a limited package nothing installs the
//! rule, and every text runs.

use std::cell::RefCell;
use std::sync::OnceLock;

/// The texts that the build read, separated by NUL. Read by all threads; only
/// the entry of a program with the rule sets it.
static READ_TEXTS: OnceLock<&'static str> = OnceLock::new();

crate::perry_thread_local! {
    /// The texts of the marked call that is about to run.
    static MARKED: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Set the rule. `texts` are separated by NUL.
///
/// # Safety
/// `texts` holds `len` bytes of UTF-8 that live as long as the program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_text_rule_install(texts: *const u8, len: usize) {
    let bytes = if len == 0 {
        &[]
    } else {
        // SAFETY: the caller's contract.
        unsafe { std::slice::from_raw_parts(texts, len) }
    };
    let _ = READ_TEXTS.set(std::str::from_utf8(bytes).unwrap_or_default());
}

/// Gives `texts` back: the last argument of a call of `callee`, or the list of
/// all of them. `callee` is `true` where the compiler knows what it is.
#[unsafe(no_mangle)]
pub extern "C" fn js_text_mark(callee: f64, texts: f64) -> f64 {
    if is_set() {
        let known = callee.to_bits() == crate::value::TAG_TRUE || is_evaluator(callee);
        let marked = known.then(|| strings(texts)).flatten();
        MARKED.with(|slot| slot.replace(marked));
    }
    texts
}

fn read_texts() -> Option<&'static str> {
    #[cfg(test)]
    if let Some(texts) = tests::READ_TEXTS.with(std::cell::Cell::get) {
        return Some(texts);
    }
    READ_TEXTS.get().copied()
}

pub(crate) fn is_set() -> bool {
    read_texts().is_some()
}

fn is_evaluator(value: f64) -> bool {
    use crate::object::{BuiltinConstructorIdentity, constructor_identity};
    constructor_identity(value) == Some(BuiltinConstructorIdentity::Function)
        || crate::object::is_global_eval(value)
}

/// The text or the elements of the list; `None` unless all are strings.
fn strings(texts: f64) -> Option<Vec<String>> {
    let string = |value: f64| {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let (text, len) = crate::string::str_bytes_from_jsvalue(value, &mut scratch)?;
        // SAFETY: the bytes of a live string, copied before anything allocates.
        let bytes = unsafe { std::slice::from_raw_parts(text, len as usize) };
        Some(std::str::from_utf8(bytes).unwrap_or("").to_string())
    };
    if crate::JSValue::from_bits(texts.to_bits()).is_any_string() {
        return Some(vec![string(texts)?]);
    }
    crate::object::property_ops::set::array_ptr_from_value(texts)?;
    let values = crate::object::global_this_rest_array_values(texts);
    let all = |value: &f64| crate::JSValue::from_bits(value.to_bits()).is_any_string();
    values
        .iter()
        .all(all)
        .then(|| values.into_iter().map(|value| string(value)).collect())?
}

/// What a call of `eval` or `Function` through its value may run. Taken before
/// the arguments become strings, which can run code of the program.
pub(crate) struct Entered(Option<Vec<String>>);

pub(crate) fn enter() -> Entered {
    Entered(is_set().then(|| MARKED.with(|slot| slot.take())).flatten())
}

impl Entered {
    /// `Function(...texts)`.
    pub(crate) fn check_function(&self, texts: &[String]) {
        self.check(texts, || {
            let (body, parameters) = match texts.split_last() {
                Some((body, parameters)) => (body.as_str(), parameters.join(",")),
                None => ("", String::new()),
            };
            // As the compiler writes it (`dynamic_code::constant_source`).
            format!("(function({parameters}){{\n{body}\n}})")
        });
    }

    /// `eval(text)`.
    pub(crate) fn check_eval(&self, text: &str) {
        self.check(&[text.to_string()], || text.to_string());
    }

    fn check(&self, texts: &[String], source: impl FnOnce() -> String) {
        let Some(read) = read_texts() else {
            return;
        };
        let marked = self
            .0
            .as_ref()
            .is_some_and(|marked| !marked.is_empty() && texts.ends_with(marked));
        let empty = texts.iter().all(|text| text.trim().is_empty());
        let was_read = || {
            let source = source();
            read.split('\0').any(|text| text == source)
        };
        if !(marked || empty || was_read()) {
            refuse(texts.last().map_or("", String::as_str));
        }
    }
}

fn refuse(text: &str) -> ! {
    let start: String = text.chars().take(60).collect();
    let more = if start.len() < text.len() { "..." } else { "" };
    let message = format!(
        "perry.permissions: this program text was not in the source that the build checked, so it \
         does not run: {start:?}{more}. A file that may do everything has to call `Function` or \
         `eval` by that name; a package needs \"*\" in perry.permissions."
    );
    let text = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let kind = crate::error::ERROR_KIND_EVAL_ERROR;
    crate::exception::throw_core(crate::error::CoreError::kind(kind, text))
}

#[cfg(test)]
#[path = "text_rule_tests.rs"]
mod tests;
