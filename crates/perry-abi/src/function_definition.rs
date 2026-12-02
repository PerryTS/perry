//! Author definition metadata of a compiled body (module, display name,
//! one-based line and column, zero-based character position), stored as an
//! immutable tail of the body's own `JsFunctionInfo` constant. A function
//! object reaches it through its info: nothing copies it at startup and no
//! table keys it.
use crate::{JsFunctionInfo, FN_COMPILED_BODY};

/// The definition tail (codegen: `{ i32 x 7 }`, 4-byte aligned). The string
/// deltas are relative to the info's start, like the name range.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionDefinitionRecord {
    pub module_delta: i32,
    pub module_len: u32,
    pub name_delta: i32,
    pub name_len: u32,
    pub line: u32,
    pub column: u32,
    pub character_position: u32,
}

/// A definition read in place from its image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionDefinition<'a> {
    pub module: &'a [u8],
    pub name: &'a [u8],
    pub line: u32,
    pub column: u32,
    pub character_position: u32,
}

impl JsFunctionInfo {
    /// The body's definition tail. Only codegen writes the offset word, and
    /// only for a compiled body; any other info answers `None`.
    pub fn definition(&self) -> Option<FunctionDefinition<'_>> {
        if self.definition == 0 || self.flags & FN_COMPILED_BODY == 0 {
            return None;
        }
        let base = (self as *const Self).cast::<u8>();
        // SAFETY: a nonzero offset names the tail inside this info's own
        // constant, and its strings live in the same image as the info.
        unsafe {
            let record = base
                .offset(self.definition as isize)
                .cast::<FunctionDefinitionRecord>()
                .read();
            let bytes = |delta: i32, len: u32| {
                if len == 0 {
                    &[][..]
                } else {
                    core::slice::from_raw_parts(base.offset(delta as isize), len as usize)
                }
            };
            Some(FunctionDefinition {
                module: bytes(record.module_delta, record.module_len),
                name: bytes(record.name_delta, record.name_len),
                line: record.line,
                column: record.column,
                character_position: record.character_position,
            })
        }
    }

    /// Test-only: an info naming a definition tail `offset` bytes after it.
    #[doc(hidden)]
    pub fn with_definition_offset(mut self, offset: i32) -> Self {
        self.definition = offset;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn body() {}

    #[repr(C)]
    struct WithTail {
        info: JsFunctionInfo,
        record: FunctionDefinitionRecord,
        module: [u8; 4],
        name: [u8; 2],
    }

    #[test]
    fn reads_the_tail_in_place_and_ignores_uncompiled_infos() {
        let mut image = WithTail {
            info: unsafe { JsFunctionInfo::from_code(body as *const u8, 0) },
            record: FunctionDefinitionRecord {
                module_delta: core::mem::offset_of!(WithTail, module) as i32,
                module_len: 4,
                name_delta: core::mem::offset_of!(WithTail, name) as i32,
                name_len: 2,
                line: 3,
                column: 7,
                character_position: 41,
            },
            module: *b"a.js",
            name: *b"fn",
        };
        assert_eq!(image.info.definition(), None);
        image.info = image
            .info
            .with_definition_offset(core::mem::offset_of!(WithTail, record) as i32);
        assert_eq!(image.info.definition(), None, "not a compiled body");
        image.info.flags |= FN_COMPILED_BODY;
        let definition = image.info.definition().unwrap();
        assert_eq!(definition.module, b"a.js");
        assert_eq!(definition.name, b"fn");
        assert_eq!(
            (
                definition.line,
                definition.column,
                definition.character_position
            ),
            (3, 7, 41)
        );
    }
}
