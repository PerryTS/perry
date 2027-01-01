//! Bounded lookup of exact author coordinates in one immutable module source.
//! Each checkpoint preserves the original UTF-16 and CRLF state. The source
//! and its index share one owner, so module replacement cannot reuse stale data.
use super::FunctionSourceLocation;

const CHECKPOINT_BYTES: usize = 256;

#[derive(Clone, Copy)]
struct Checkpoint {
    byte: usize,
    line: u32,
    column: u32,
    character_position: u32,
    previous_cr: bool,
}

impl Checkpoint {
    fn advance(&mut self, character: char) -> Option<()> {
        self.character_position = self
            .character_position
            .checked_add(character.len_utf16() as u32)?;
        match character {
            '\n' if self.previous_cr => {}
            '\r' | '\n' | '\u{2028}' | '\u{2029}' => {
                self.line = self.line.checked_add(1)?;
                self.column = 1;
            }
            _ => self.column = self.column.checked_add(character.len_utf16() as u32)?,
        }
        self.previous_cr = character == '\r';
        Some(())
    }
}

pub(super) struct IndexedModuleSource {
    source: std::sync::Arc<String>,
    /// The same text without types, of a module that has any.
    erased: Option<std::sync::Arc<String>>,
    checkpoints: Option<Vec<Checkpoint>>,
}

impl std::ops::Deref for IndexedModuleSource {
    type Target = str;
    fn deref(&self) -> &str {
        self.source.as_str()
    }
}

impl IndexedModuleSource {
    pub(super) fn new(source: String) -> Self {
        let checkpoints = Self::index(&source);
        Self {
            source: std::sync::Arc::new(source),
            erased: None,
            checkpoints,
        }
    }

    /// The retained buffer that `SourceText` views of this module share.
    pub(super) fn shared_source(&self) -> &std::sync::Arc<String> {
        self.erased.as_ref().unwrap_or(&self.source)
    }

    pub(super) fn erase_types(&mut self, module: &swc_ecma_ast::Module) {
        self.erased = super::erased_source::erased(&self.source, module).map(std::sync::Arc::new);
    }

    fn index(source: &str) -> Option<Vec<Checkpoint>> {
        let mut position = Checkpoint {
            byte: 0,
            line: 1,
            column: 1,
            character_position: 0,
            previous_cr: false,
        };
        let mut checkpoints = vec![position];
        let mut last_byte = 0;
        for (byte, character) in source.char_indices() {
            if byte - last_byte >= CHECKPOINT_BYTES {
                position.byte = byte;
                checkpoints.push(position);
                last_byte = byte;
            }
            position.advance(character)?;
        }
        Some(checkpoints)
    }

    pub(super) fn location(&self, start: u32, end: u32) -> Option<FunctionSourceLocation> {
        let Some(checkpoints) = &self.checkpoints else {
            // Preserve the existing checked-overflow behavior even for enormous
            // inputs whose later coordinates cannot be indexed in u32.
            return FunctionSourceLocation::from_source(self.source.as_str(), start, end);
        };
        let begin = usize::try_from(start.checked_sub(1)?).ok()?;
        let finish = usize::try_from(end.checked_sub(1)?).ok()?;
        if begin >= finish
            || finish > self.source.len()
            || !self.source.is_char_boundary(begin)
            || !self.source.is_char_boundary(finish)
        {
            return None;
        }
        let checkpoint_index = checkpoints.partition_point(|point| point.byte <= begin) - 1;
        let mut position = checkpoints[checkpoint_index];
        for character in self.source[position.byte..begin].chars() {
            position.advance(character)?;
        }
        if position.character_position > i32::MAX as u32 {
            return None;
        }
        Some(FunctionSourceLocation {
            start,
            end,
            line: position.line,
            column: position.column,
            character_position: position.character_position,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn equal_at(source: &IndexedModuleSource, start: u32, end: u32) {
        assert_eq!(
            source.location(start, end),
            FunctionSourceLocation::from_source(source, start, end),
            "range {start}..{end}"
        );
    }

    #[test]
    fn native_indexed_source_all_small_boundaries_match_original() {
        for text in [
            "",
            "a",
            "\r\n",
            "x\ry\nz\r\nw\u{2028}u\u{2029}v",
            "😀é中a\r\n𐀀z",
        ] {
            let source = IndexedModuleSource::new(text.to_owned());
            for start in 0..=text.len() as u32 + 2 {
                for end in 0..=text.len() as u32 + 2 {
                    equal_at(&source, start, end);
                }
            }
            equal_at(&source, u32::MAX, u32::MAX);
        }
    }

    #[test]
    fn native_indexed_source_checkpoint_crlf_and_non_bmp_match_original() {
        let source = IndexedModuleSource::new(format!(
            "{}\r\n😀é中{}\r\n𐀀tail",
            "a".repeat(255),
            "z".repeat(1300)
        ));
        for begin in 0..source.len() {
            equal_at(&source, begin as u32 + 1, source.len() as u32 + 1);
            equal_at(&source, 1, begin as u32 + 1);
        }
        let checkpoints = source.checkpoints.as_ref().unwrap();
        for point in checkpoints {
            assert!(source.is_char_boundary(point.byte));
            // CR at byte255, LF at byte256: the checkpoint must preserve CR.
            if point.byte == 256 {
                assert!(point.previous_cr);
            }
        }
    }

    #[test]
    fn native_indexed_source_bounds_scan_even_on_long_single_line() {
        let source = IndexedModuleSource::new("😀a".repeat(100_000));
        let checkpoints = source.checkpoints.as_ref().unwrap();
        for begin in (0..source.len()).step_by(1001) {
            if !source.is_char_boundary(begin) {
                continue;
            }
            let index = checkpoints.partition_point(|point| point.byte <= begin) - 1;
            assert!(begin - checkpoints[index].byte < CHECKPOINT_BYTES + 4);
            equal_at(&source, begin as u32 + 1, source.len() as u32 + 1);
        }
    }

    #[test]
    fn native_indexed_source_replacement_has_independent_coordinates() {
        let first = IndexedModuleSource::new("😀\r\nx".into());
        let second = IndexedModuleSource::new("abcdefg".into());
        equal_at(&first, 7, 8);
        equal_at(&second, 7, 8);
        assert_ne!(first.location(7, 8), second.location(7, 8));
        assert_eq!(&*first, "😀\r\nx");
        assert_eq!(&*second, "abcdefg");
    }
}
