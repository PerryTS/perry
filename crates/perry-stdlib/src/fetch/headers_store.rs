//! `HeadersStore` — the insertion-ordered (lowercase-name, value) list behind
//! every `Headers` object, and `HeadersPayload`, the record the object owns.
//!
//! Split out of `fetch/mod.rs` to keep that file under the 2000-line cap
//! (`scripts/check/check_file_size.sh`).

#[derive(Clone, Default)]
pub(super) struct HeadersStore {
    /// (lowercase_name, value) entries — insertion order preserved
    pub(super) entries: Vec<(String, String)>,
    /// The names not given in lowercase, as first given. Only `util.inspect`
    /// shows them; everything else reads the lowercase name.
    spellings: Vec<String>,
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
/// Strings of its own.
impl perry_runtime::native_payload::Payload for HeadersPayload {
    const RELEASE: perry_runtime::native_payload::ReleaseKind =
        perry_runtime::native_payload::ReleaseKind::Leaf;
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
            + self.spellings.capacity() * std::mem::size_of::<String>()
            + self.spellings.iter().map(String::capacity).sum::<usize>()
    }
}

impl HeadersStore {
    /// A name already present keeps its position.
    pub(super) fn set(&mut self, key: &str, value: &str) {
        let lk = key.to_ascii_lowercase();
        self.spellings.retain(|s| !s.eq_ignore_ascii_case(key));
        if key != lk {
            self.spellings.push(key.to_string());
        }
        let Some(at) = self.entries.iter().position(|(k, _)| *k == lk) else {
            self.entries.push((lk, value.to_string()));
            return;
        };
        self.entries[at].1 = value.to_string();
        let mut index = 0;
        self.entries.retain(|(k, _)| {
            index += 1;
            index - 1 <= at || *k != lk
        });
    }
    /// Web Fetch `Headers.append` — combines repeated normal headers with
    /// `", "`, but keeps `Set-Cookie` values as separate entries so
    /// `getSetCookie()` can return them individually.
    pub(super) fn append(&mut self, key: &str, value: &str) {
        let lk = key.to_ascii_lowercase();
        if key != lk && !self.has(&lk) {
            self.spellings.push(key.to_string());
        }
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
    fn spelled(&self, name: String) -> String {
        let spelling = self
            .spellings
            .iter()
            .find(|s| s.eq_ignore_ascii_case(&name));
        spelling.cloned().unwrap_or(name)
    }
    /// The entries under the names they were given, for a copy of the list.
    pub(super) fn spelled_entries(&self) -> Vec<(String, String)> {
        let entries = self.entries.iter().cloned();
        entries.map(|(k, v)| (self.spelled(k), v)).collect()
    }
    /// The fields `util.inspect` prints, one per name.
    pub(super) fn inspect_fields(&self) -> Vec<(String, String)> {
        let fields = self.request_fields().into_iter();
        fields.map(|(k, v)| (self.spelled(k), v)).collect()
    }
    pub(super) fn has(&self, key: &str) -> bool {
        let lk = key.to_ascii_lowercase();
        self.entries.iter().any(|(k, _)| *k == lk)
    }
    pub(super) fn delete(&mut self, key: &str) {
        let lk = key.to_ascii_lowercase();
        self.entries.retain(|(k, _)| *k != lk);
        self.spellings.retain(|s| !s.eq_ignore_ascii_case(key));
    }
    pub(super) fn set_cookie_values(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(k, _)| k == "set-cookie")
            .map(|(_, v)| v.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(store: &HeadersStore) -> String {
        let fields = store.inspect_fields().into_iter();
        let fields: Vec<_> = fields.map(|(k, v)| format!("{k}={v}")).collect();
        fields.join("; ")
    }

    #[test]
    fn a_name_prints_as_first_given_and_set_keeps_its_place() {
        let mut store = HeadersStore::default();
        store.append("X-One", "1");
        store.append("two", "2");
        store.append("x-ONE", "3");
        store.append("Set-Cookie", "a");
        store.append("set-cookie", "b");
        assert_eq!(printed(&store), "X-One=1, 3; two=2; Set-Cookie=a, b");
        assert_eq!(store.get("x-one").as_deref(), Some("1, 3"));

        let mut copy = HeadersStore::default();
        for (name, value) in store.spelled_entries() {
            copy.append(&name, &value);
        }
        assert_eq!(printed(&copy), printed(&store));
        assert_eq!(copy.set_cookie_values(), ["a", "b"]);

        store.set("x-one", "4");
        store.set("SET-COOKIE", "c");
        assert_eq!(printed(&store), "x-one=4; two=2; SET-COOKIE=c");
        store.delete("Set-Cookie");
        store.append("set-cookie", "d");
        assert_eq!(printed(&store), "x-one=4; two=2; set-cookie=d");
    }
}
