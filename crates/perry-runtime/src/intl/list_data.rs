//! `Intl.ListFormat` on ICU4X `icu_list` compiled data (`intl-full-data`):
//! CLDR list patterns for every locale, including the conditional patterns
//! (Spanish `y` → `e` before /i/, `o` → `u` before /o/, Hebrew `ו` before
//! non-Hebrew text).

use icu_list::options::{ListFormatterOptions, ListLength};
use icu_list::ListFormatter;
use writeable::{Part, PartsWrite, Writeable};

struct Sink {
    parts: Vec<(&'static str, String)>,
    current: Option<&'static str>,
}

impl std::fmt::Write for Sink {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let kind = self.current.unwrap_or("literal");
        match self.parts.last_mut() {
            // `with_part` opened the current element with an empty part.
            Some((k, v)) if *k == kind => v.push_str(s),
            _ => self.parts.push((kind, s.to_string())),
        }
        Ok(())
    }
}

impl PartsWrite for Sink {
    type SubPartsWrite = Self;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Self::SubPartsWrite) -> std::fmt::Result,
    ) -> std::fmt::Result {
        let outer = self.current;
        if part == icu_list::parts::ELEMENT {
            self.current = Some("element");
            // Each element is its own part, even when two are adjacent.
            self.parts.push(("element", String::new()));
        } else if part == icu_list::parts::LITERAL {
            self.current = Some("literal");
        }
        let result = write(self);
        self.current = outer;
        result
    }
}

/// The typed parts of `items` joined in `locale`, or `None` without data.
pub(crate) fn list_parts(
    locale: &str,
    items: &[String],
    list_type: &str,
    style: &str,
) -> Option<Vec<(&'static str, String)>> {
    let parsed: icu_locale_core::Locale = locale.parse().ok()?;
    let length = match style {
        "short" => ListLength::Short,
        "narrow" => ListLength::Narrow,
        _ => ListLength::Wide,
    };
    let options = ListFormatterOptions::default().with_length(length);
    let prefs = (&parsed).into();
    let formatter = match list_type {
        "disjunction" => ListFormatter::try_new_or(prefs, options),
        "unit" => ListFormatter::try_new_unit(prefs, options),
        _ => ListFormatter::try_new_and(prefs, options),
    }
    .ok()?;
    let mut sink = Sink {
        parts: Vec::new(),
        current: None,
    };
    formatter
        .format(items.iter().map(String::as_str))
        .write_to_parts(&mut sink)
        .ok()?;
    let hebrew = parsed.id.language.as_str() == "he";
    Some(
        sink.parts
            .into_iter()
            .filter(|(k, v)| *k == "element" || !v.is_empty())
            .map(|(k, v)| {
                // ICU4C's Hebrew handler joins non-Hebrew text with "ו-" (hyphen-minus);
                // ICU4X's data carries U+2011.
                if hebrew && k == "literal" {
                    (k, v.replace("ו\u{2011}", "ו-"))
                } else {
                    (k, v)
                }
            })
            .collect(),
    )
}
