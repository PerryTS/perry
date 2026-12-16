//! What a drop hands to the program.

use crate::js;

#[derive(Default)]
pub struct Dropped {
    pub text: Option<String>,
    /// Absolute paths.
    pub files: Vec<String>,
    pub urls: Vec<String>,
}

impl Dropped {
    /// Call `callback` with `{ text?, files?, urls? }`, leaving out what was not dropped.
    pub fn deliver(&self, callback: f64) {
        let text = || js::string(self.text.as_deref().unwrap_or_default());
        let files = || js::strings(&self.files);
        let urls = || js::strings(&self.urls);
        let mut fields: Vec<(&str, &dyn Fn() -> f64)> = Vec::new();
        if self.text.is_some() {
            fields.push(("text", &text));
        }
        if !self.files.is_empty() {
            fields.push(("files", &files));
        }
        if !self.urls.is_empty() {
            fields.push(("urls", &urls));
        }
        js::call(callback, || js::object(&fields));
    }
}
