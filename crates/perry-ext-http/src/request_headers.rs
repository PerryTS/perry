//! The headers of a client request: what the program set, in its order and with
//! its own values. Their text is made once, when the head is rendered.
//!
//! `options.headers` is an object, or a raw array, `[[name, value], ...]` or
//! `[name, value, ...]`. The raw form is sent as it is: it keeps duplicate
//! fields and gets no implicit `Host` or `Authorization`.

use crate::server::response::header_values::{self as values, Fields};

use perry_codec::base64::{Engine as _, engine::general_purpose};
use perry_ffi::{JsValue, StringHeader, TransientRootScope, TransientRootedNanbox, alloc_string};

/// Name and value of each field; the values are NaN-boxed roots of the request.
#[derive(Default)]
pub(crate) struct Headers(Vec<(String, u64)>);

impl Headers {
    fn position(&self, name: &str) -> Option<usize> {
        self.0
            .iter()
            .position(|(key, _)| key.eq_ignore_ascii_case(name))
    }

    pub(crate) fn get(&self, name: &str) -> Option<f64> {
        let index = self.position(name)?;
        Some(f64::from_bits(self.0[index].1))
    }

    /// The value where it is text: reading any other one could run JS.
    pub(crate) fn text(&self, name: &str) -> Option<String> {
        JsValue::from_bits(self.get(name)?.to_bits()).to_owned_string()
    }

    pub(crate) fn set(&mut self, name: &str, value: f64) {
        let field = (name.to_string(), value.to_bits());
        match self.position(name) {
            Some(index) => self.0[index] = field,
            None => self.0.push(field),
        }
    }

    /// Like [`Headers::set`], but a field keeps the spelling of its name.
    pub(crate) fn replace(&mut self, name: &str, value: f64) {
        if let Some(index) = self.position(name) {
            self.0[index].1 = value.to_bits();
        }
    }

    pub(crate) fn remove(&mut self, name: &str) {
        self.0.retain(|(key, _)| !key.eq_ignore_ascii_case(name));
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// The lines of a head, when every value is text already.
    pub(crate) fn lines(&self) -> Option<Vec<(String, String)>> {
        let line = |(name, value): &(String, u64)| {
            Some((name.clone(), JsValue::from_bits(*value).to_owned_string()?))
        };
        self.0.iter().map(line).collect()
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(name, _)| name.as_str())
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = u64> + '_ {
        self.0.iter().map(|(_, value)| *value)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut u64> {
        self.0.iter_mut().map(|(_, value)| value)
    }
}

/// The headers of a request that does not exist yet.
#[derive(Default)]
pub(crate) struct Given {
    fields: Vec<(String, TransientRootedNanbox)>,
    /// `options.headers` as a raw array: the lines to send.
    pub(crate) raw: Option<Vec<(String, String)>>,
}

impl Given {
    /// Read and check `options.headers`. Nothing of a refused request has been
    /// set up yet.
    pub(crate) fn read(scope: &TransientRootScope, options: f64) -> Self {
        let mut out = Self::default();
        let given = scope.root_nanbox(crate::request_agent::option(options, "headers"));
        if values::is_array(given.get()) {
            out.raw = Some(values::raw_fields(given.get()));
        } else if JsValue::from_bits(given.get().to_bits()).is_pointer() {
            let form = Fields::of(scope, given.get());
            for index in 0..form.len(given.get()) {
                let (name, value) = form.get(scope, &given, index);
                if name.eq_ignore_ascii_case("host") && values::is_array(value.get()) {
                    perry_ffi::throw_with_code(
                        "The \"options.headers.host\" property must be of type string.",
                        "ERR_INVALID_ARG_TYPE",
                        perry_ffi::ErrorKind::TypeError,
                    );
                }
                values::validate(0, &name, value.get());
                let same = |(key, _): &(String, _)| key.eq_ignore_ascii_case(&name);
                match out.fields.iter().position(same) {
                    Some(own) => out.fields[own] = (name, value),
                    None => out.fields.push((name, value)),
                }
            }
        }
        out
    }

    pub(crate) fn text(&self, name: &str) -> Option<String> {
        let (_, value) = self
            .fields
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))?;
        JsValue::from_bits(value.get().to_bits()).to_owned_string()
    }

    /// Add a field of Node's own. As in Node, an empty one of the program
    /// counts as none.
    pub(crate) fn add(&mut self, scope: &TransientRootScope, name: &str, value: &str) {
        let falsy = |value: f64| !crate::server::response_payload::truthy(value);
        let own = self
            .fields
            .iter()
            .position(|(key, _)| key.eq_ignore_ascii_case(name));
        if self.raw.is_some() || own.is_some_and(|own| !falsy(self.fields[own].1.get())) {
            return;
        }
        let value = JsValue::from_string_ptr(alloc_string(value).as_raw());
        let field = (
            name.to_string(),
            scope.root_nanbox(f64::from_bits(value.bits())),
        );
        match own {
            Some(own) => self.fields[own] = field,
            None => self.fields.push(field),
        }
    }

    /// Take the fields. Nothing roots their values until the request has them.
    pub(crate) fn headers(&mut self) -> Headers {
        let field = |(name, value): (String, TransientRootedNanbox)| (name, value.get().to_bits());
        Headers(
            std::mem::take(&mut self.fields)
                .into_iter()
                .map(field)
                .collect(),
        )
    }
}

/// The `Authorization` header `user:password` makes.
pub(crate) fn basic(auth: &str) -> String {
    format!(
        "Basic {}",
        general_purpose::STANDARD.encode(auth.as_bytes())
    )
}

unsafe extern "C-unwind" {
    /// `decodeURIComponent`: throws a URIError for a malformed escape.
    fn js_decode_uri_component(value: f64) -> i64;
}

unsafe extern "C" {
    fn js_object_has_own(object: f64, key: f64) -> f64;
}

/// The credentials of a URL string as `user:password`, unless the options have
/// an `auth` of their own: an undefined one still hides the URL's, and a
/// malformed URL throws all the same, as in Node.
pub(crate) unsafe fn url_auth(url: f64, options: f64) -> Option<String> {
    if !crate::is_string_value(url) {
        return None;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let url = scope.root_nanbox(url);
    let options = scope.root_nanbox(options);
    let parts = {
        let url = JsValue::from_bits(url.get().to_bits()).to_owned_string()?;
        let url = url::Url::parse(&url).ok()?;
        let password = url.password().unwrap_or_default();
        if url.username().is_empty() && password.is_empty() {
            return None;
        }
        [url.username(), password].map(|part| {
            let part = JsValue::from_string_ptr(alloc_string(part).as_raw());
            scope.root_nanbox(f64::from_bits(part.bits()))
        })
    };
    // No Rust string is alive here: a throw runs no destructors.
    let decoded = parts.map(|part| {
        let decoded = unsafe { js_decode_uri_component(part.get()) };
        let decoded = JsValue::from_string_ptr(decoded as *mut StringHeader);
        scope.root_nanbox(f64::from_bits(decoded.bits()))
    });
    if JsValue::from_bits(options.get().to_bits()).is_pointer() {
        let key = JsValue::from_string_ptr(alloc_string("auth").as_raw());
        let own = unsafe { js_object_has_own(options.get(), f64::from_bits(key.bits())) };
        if JsValue::from_bits(own.to_bits()).to_bool() {
            return None;
        }
    }
    let [user, password] = decoded.map(|part| {
        JsValue::from_bits(part.get().to_bits())
            .to_owned_string()
            .unwrap_or_default()
    });
    Some(format!("{user}:{password}"))
}
