use alloc::string::String;

/// The source text of `Function(...texts)`, the parameters first and the body
/// last. The build lists the texts that it read in this form, and the runtime
/// looks them up in it (`perry.permissions`).
pub fn function_source(texts: &[String]) -> String {
    let (body, parameters) = match texts.split_last() {
        Some((body, parameters)) => (body.as_str(), parameters.join(",")),
        None => ("", String::new()),
    };
    alloc::format!("(function({parameters}){{\n{body}\n}})")
}
