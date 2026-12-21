//! The keys written after a menu item.

/// A key and its modifiers. `command` is the Control key on a system without a Command key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shortcut {
    /// In lower case.
    pub key: String,
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}

impl Shortcut {
    /// `"Cmd+Shift+N"`, or a key alone: `"n"` is Command and N, `"N"` is Command, Shift and N.
    /// `None` for a modifier without a name here, so that its key alone does nothing.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        // The plus sign is also a key.
        let (modifiers, key) = match text.strip_suffix('+') {
            Some(rest) => (rest.strip_suffix('+').unwrap_or(rest), "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        let mut shortcut = Self {
            key: key.to_lowercase(),
            ..Self::default()
        };
        if modifiers.is_empty() {
            shortcut.command = true;
            shortcut.shift = key.len() == 1 && key != shortcut.key;
            return Some(shortcut);
        }
        for modifier in modifiers.split('+') {
            match modifier.trim().to_lowercase().as_str() {
                "cmd" | "command" => shortcut.command = true,
                "shift" => shortcut.shift = true,
                "option" | "alt" => shortcut.option = true,
                "ctrl" | "control" => shortcut.control = true,
                _ => return None,
            }
        }
        Some(shortcut)
    }

    /// The names of the modifiers it holds, on a system without a Command key.
    pub fn modifiers<'a>(&self, control: &'a str, alt: &'a str, shift: &'a str) -> Vec<&'a str> {
        [
            (self.command || self.control, control),
            (self.option, alt),
            (self.shift, shift),
        ]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_alone_takes_command_and_a_capital_takes_shift() {
        for (text, names, key) in [
            ("n", "Ctrl", "n"),
            ("S", "Ctrl Shift", "s"),
            ("+", "Ctrl", "+"),
            ("Return", "Ctrl", "return"),
            ("Cmd+S", "Ctrl", "s"),
            ("Cmd++", "Ctrl", "+"),
            ("Shift+F5", "Shift", "f5"),
            ("ctrl + alt + Delete", "Ctrl Alt", "delete"),
        ] {
            let shortcut = Shortcut::parse(text).unwrap();
            let modifiers = shortcut.modifiers("Ctrl", "Alt", "Shift").join(" ");
            assert_eq!(
                (modifiers.as_str(), shortcut.key.as_str()),
                (names, key),
                "{text}"
            );
        }
        assert_eq!(Shortcut::parse(""), None);
        assert_eq!(Shortcut::parse("Fn+N"), None);
    }
}
