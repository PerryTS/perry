//! A value a program stores with `preferencesSet`.

use super::{Cipher, FileStore};
use perry_ffi::JsValue;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Preference {
    Text(String),
    Number(f64),
}

impl Preference {
    pub fn from_js(value: f64) -> Self {
        let js = JsValue::from_bits(value.to_bits());
        match js.to_owned_string() {
            Some(text) => Self::Text(text),
            None if js.is_int32() => Self::Number(js.to_number()),
            None => Self::Number(value),
        }
    }

    pub fn to_js(&self) -> f64 {
        match self {
            Self::Text(text) => crate::js::string(text),
            Self::Number(number) => *number,
        }
    }

    /// The form a [`FileStore`] keeps. [`TEXT`] goes before a string that would be read back
    /// as a number.
    fn encode(self) -> String {
        match self {
            Self::Text(text) if text.parse::<f64>().is_ok() || text.starts_with(TEXT) => {
                format!("{TEXT}{text}")
            }
            Self::Text(text) => text,
            Self::Number(number) => number.to_string(),
        }
    }

    fn decode(stored: &str) -> Self {
        match (stored.strip_prefix(TEXT), stored.parse()) {
            (Some(text), _) => Self::Text(text.to_string()),
            (None, Ok(number)) => Self::Number(number),
            (None, Err(_)) => Self::Text(stored.to_string()),
        }
    }
}

const TEXT: char = '\u{1}';

/// Preferences in a file, for a system that has no store for them.
pub struct FilePreferences(FileStore);

impl FilePreferences {
    /// See [`FileStore::open`] for `shared`.
    pub fn open(path: PathBuf, shared: &Path) -> Self {
        Self(FileStore::open(path, shared, Cipher::NONE))
    }

    pub fn get(&self, key: &str) -> Option<Preference> {
        self.0.get(key).map(Preference::decode)
    }

    pub fn set(&mut self, key: &str, value: Preference) {
        self.0.set(key, value.encode());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_keeps_its_type() {
        let values = [
            Preference::Text("007".into()),
            Preference::Text("inf".into()),
            Preference::Text(String::new()),
            Preference::Text("\u{1}5".into()),
            Preference::Number(1_797_000_000_123.0),
            Preference::Number(-0.1),
        ];
        for value in values {
            assert_eq!(Preference::decode(&value.clone().encode()), value);
            assert_eq!(Preference::from_js(value.to_js()), value);
        }
        assert_eq!(
            Preference::from_js(f64::from_bits(JsValue::from_int32(3).bits())),
            Preference::Number(3.0)
        );
        assert_eq!(
            Preference::from_js(f64::from_bits(0x7FF9_0200_0000_7365)),
            Preference::Text("es".into())
        );
    }
}
