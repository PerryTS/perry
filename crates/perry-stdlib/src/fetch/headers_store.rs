//! `HeadersStore` — the insertion-ordered (lowercase-name, value) list behind
//! every `Headers` object, and `HeadersPayload`, the record the object owns.
//!
//! Split out of `fetch/mod.rs` to keep that file under the 2000-line cap
//! (`scripts/check_file_size.sh`). Nothing about the types changed; the
//! visibility is widened from private-to-`mod.rs` to `pub(super)` because the
//! items now live one module down.

#[derive(Clone, Default)]
pub(super) struct HeadersStore {
    /// (lowercase_name, value) entries — insertion order preserved
    pub(super) entries: Vec<(String, String)>,
}

/// The native record a `Headers` object owns (`HEADERS_FAMILY`, the payload
/// cell in the object's `native_state` slot). Plain Rust data only: the
/// object itself carries every JS value (expandos are its own properties).
pub(crate) struct HeadersPayload {
    pub(super) store: HeadersStore,
    /// WHATWG guard "immutable" (`Response.error()` / `Response.redirect()`
    /// headers): `set` / `append` / `delete` throw a TypeError.
    pub(super) immutable: bool,
}

impl HeadersStore {
    /// The heap bytes the list retains: the payload's external bytes.
    pub(super) fn retained_bytes(&self) -> usize {
        self.entries.capacity() * std::mem::size_of::<(String, String)>()
            + self
                .entries
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity())
                .sum::<usize>()
    }
}

impl HeadersStore {
    pub(super) fn set(&mut self, key: &str, value: &str) {
        let lk = key.to_ascii_lowercase();
        self.entries.retain(|(k, _)| *k != lk);
        self.entries.push((lk, value.to_string()));
    }
    /// Web Fetch `Headers.append` — combines repeated normal headers with
    /// `", "`, but keeps `Set-Cookie` values as separate entries so
    /// `getSetCookie()` can return them individually.
    pub(super) fn append(&mut self, key: &str, value: &str) {
        let lk = key.to_ascii_lowercase();
        if lk == "set-cookie" {
            self.entries.push((lk, value.to_string()));
            return;
        }
        for entry in self.entries.iter_mut() {
            if entry.0 == lk {
                entry.1.push_str(", ");
                entry.1.push_str(value);
                return;
            }
        }
        self.entries.push((lk, value.to_string()));
    }
    pub(super) fn get(&self, key: &str) -> Option<String> {
        let lk = key.to_ascii_lowercase();
        if lk == "set-cookie" {
            let values: Vec<&str> = self
                .entries
                .iter()
                .filter(|(k, _)| *k == lk)
                .map(|(_, v)| v.as_str())
                .collect();
            if values.is_empty() {
                None
            } else {
                Some(values.join(", "))
            }
        } else {
            self.entries
                .iter()
                .find(|(k, _)| *k == lk)
                .map(|(_, v)| v.clone())
        }
    }
    /// The list as a request sends it: one entry per name, in the order the
    /// names were first added, each holding the value `get` reads (repeated
    /// `Set-Cookie` entries combined, as undici does on a request).
    pub(super) fn request_fields(&self) -> Vec<(String, String)> {
        let mut fields: Vec<(String, String)> = Vec::with_capacity(self.entries.len());
        for (name, value) in &self.entries {
            match fields.iter_mut().find(|(sent, _)| sent == name) {
                Some((_, sent)) => {
                    sent.push_str(", ");
                    sent.push_str(value);
                }
                None => fields.push((name.clone(), value.clone())),
            }
        }
        fields
    }
    pub(super) fn has(&self, key: &str) -> bool {
        let lk = key.to_ascii_lowercase();
        self.entries.iter().any(|(k, _)| *k == lk)
    }
    pub(super) fn delete(&mut self, key: &str) {
        let lk = key.to_ascii_lowercase();
        self.entries.retain(|(k, _)| *k != lk);
    }
    pub(super) fn set_cookie_values(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(k, _)| k == "set-cookie")
            .map(|(_, v)| v.clone())
            .collect()
    }
}
