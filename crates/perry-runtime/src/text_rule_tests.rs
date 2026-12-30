use super::*;

thread_local! {
    /// The rule of one test: the real one holds for the whole process.
    pub(super) static READ_TEXTS: std::cell::Cell<Option<&'static str>> =
        const { std::cell::Cell::new(None) };
}

const READ: &str = "(function(a){\nreturn a\n})\x001 + 1";

struct Rule;

impl Rule {
    fn set() -> Self {
        READ_TEXTS.set(Some(READ));
        Rule
    }
}

impl Drop for Rule {
    fn drop(&mut self) {
        READ_TEXTS.set(None);
        MARKED.with(|slot| slot.take());
    }
}

fn string(text: &str) -> f64 {
    let text = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(text as i64)
}

fn owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| text.to_string()).collect()
}

/// Does this call of `Function` run?
fn runs(texts: &[&str]) -> bool {
    let entered = enter();
    let texts = owned(texts);
    crate::exception::catch_js_throw(|| entered.check_function(&texts)).is_ok()
}

fn builtin(name: &str) -> f64 {
    crate::object::js_get_global_this_builtin_value(name.as_ptr(), name.len())
}

const KNOWN: f64 = f64::from_bits(crate::value::TAG_TRUE);

#[test]
fn a_text_that_was_not_read_does_not_run() {
    let _rule = Rule::set();
    assert!(runs(&["a", "return a"]));
    assert!(runs(&[]) && runs(&[""]));
    assert!(!runs(&["return a"]));
    assert!(!runs(&["b", "return a"]));
    assert!(crate::exception::catch_js_throw(|| enter().check_eval("1 + 1")).is_ok());
    assert!(crate::exception::catch_js_throw(|| enter().check_eval("1 + 2")).is_err());
}

#[test]
fn without_the_rule_every_text_runs() {
    assert!(runs(&["return a"]));
    js_text_mark(KNOWN, string("return a"));
    assert!(MARKED.with(|slot| slot.borrow().is_none()));
}

#[test]
fn a_mark_is_for_one_call_and_its_own_text() {
    let _rule = Rule::set();
    js_text_mark(KNOWN, string("return b"));
    assert!(runs(&["b", "return b"]));
    assert!(!runs(&["b", "return b"]));
    js_text_mark(KNOWN, string("return b"));
    assert!(!runs(&["return c"]));
    assert!(!runs(&["return b"]));
}

#[test]
fn a_mark_on_another_function_does_nothing() {
    let _rule = Rule::set();
    let eval = builtin("eval");
    js_text_mark(eval, string("1 + 2"));
    assert!(crate::exception::catch_js_throw(|| enter().check_eval("1 + 2")).is_ok());
    js_text_mark(
        f64::from_bits(crate::value::TAG_UNDEFINED),
        string("return b"),
    );
    assert!(!runs(&["return b"]));
    js_text_mark(builtin("Object"), string("return b"));
    assert!(!runs(&["return b"]));
    js_text_mark(builtin("Function"), string("return b"));
    assert!(runs(&["return b"]));
}

/// A text that runs may name `Function`, but not lend the name to another.
#[cfg(feature = "dyn-eval")]
#[test]
fn a_running_text_calls_function_by_its_own_name_only() {
    let _rule = Rule::set();
    let call = |texts: &[&str], args: &[f64]| {
        crate::exception::catch_js_throw(|| {
            let function = crate::dyn_eval::dyn_function_from_strings(&owned(texts));
            // SAFETY: a function the evaluator just made, and live arguments.
            unsafe {
                crate::closure::call_value(function, crate::closure::plain_call_receiver(), args)
            }
        })
    };
    let text = || string("return 7");
    let seven = |result: Result<f64, f64>| result.is_ok_and(|value| value == 7.0);
    assert!(seven(call(&["s", "return Function(s)()"], &[text()])));
    assert!(seven(call(&["s", "return new Function(s)()"], &[text()])));
    assert!(!seven(call(
        &["s", "return (() => {}).constructor(s)()"],
        &[text()]
    )));
    for name in ["Function", "F"] {
        let body = format!("return {name}(s)()");
        let result = call(&[name, "s", &body], &[builtin("Function"), text()]);
        assert!(!seven(result), "{name}");
    }
    let result = call(
        &["eval", "s", "return eval(s)"],
        &[builtin("eval"), string("7")],
    );
    assert!(!seven(result));
    assert!(seven(call(&["s", "return eval(s)"], &[string("7")])));
}
