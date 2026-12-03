//! Original function coordinates for the native renderer's author-entry metadata.
//! These are UTF-16 source positions, never machine addresses or caller positions.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionSourceLocation {
    /// Original SWC BytePos range: one-based, end exclusive.
    pub start: u32,
    pub end: u32,
    /// One-based ECMAScript line and UTF-16 column.
    pub line: u32,
    pub column: u32,
    /// Zero-based UTF-16 position, bounded by Blink's signed position ABI.
    pub character_position: u32,
}

impl FunctionSourceLocation {
    pub fn from_source(source: &str, start: u32, end: u32) -> Option<Self> {
        let begin = usize::try_from(start.checked_sub(1)?).ok()?;
        let finish = usize::try_from(end.checked_sub(1)?).ok()?;
        if begin >= finish || finish > source.len() || !source.is_char_boundary(finish) {
            return None;
        }
        let prefix = source.get(..begin)?;
        let mut line = 1u32;
        let mut column = 1u32;
        let mut character_position = 0u32;
        let mut previous_cr = false;
        for character in prefix.chars() {
            character_position = character_position.checked_add(character.len_utf16() as u32)?;
            match character {
                '\n' if previous_cr => {}
                '\r' | '\n' | '\u{2028}' | '\u{2029}' => {
                    line = line.checked_add(1)?;
                    column = 1;
                }
                _ => column = column.checked_add(character.len_utf16() as u32)?,
            }
            previous_cr = character == '\r';
        }
        if character_position > i32::MAX as u32 {
            return None;
        }
        Some(Self {
            start,
            end,
            line,
            column,
            character_position,
        })
    }
}
