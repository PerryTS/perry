//! The symbol table of a relocatable wasm object, as LLVM writes it: the
//! `linking` custom section of the WebAssembly tool conventions.

/// One symbol of a wasm object.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct WasmSymbol<'a> {
    pub name: &'a str,
    pub undefined: bool,
    pub function: bool,
}

const CUSTOM_SECTION: u8 = 0;
const IMPORT_SECTION: u8 = 2;
const LINKING_VERSION: u32 = 2;
const SYMBOL_TABLE: u8 = 8;
const FLAG_UNDEFINED: u32 = 0x10;
const FLAG_EXPLICIT_NAME: u32 = 0x40;
/// Import and symbol kinds share an index space each: function, table,
/// memory, global, tag.
const IMPORT_KINDS: usize = 5;

/// The named symbols of `object`, or `None` when it is not a relocatable wasm
/// object this reader understands in full.
pub(super) fn read(object: &[u8]) -> Option<Vec<WasmSymbol<'_>>> {
    let mut r = Reader(object.strip_prefix(b"\0asm\x01\0\0\0")?);
    let mut imports: [Vec<&str>; IMPORT_KINDS] = Default::default();
    let mut symbols = None;
    while !r.0.is_empty() {
        let id = r.byte()?;
        let size = r.leb()?;
        let mut section = Reader(r.take(size)?);
        if id == IMPORT_SECTION {
            read_imports(&mut section, &mut imports)?;
        } else if id == CUSTOM_SECTION && section.name()? == "linking" {
            if section.leb()? != LINKING_VERSION {
                return None;
            }
            while !section.0.is_empty() {
                let kind = section.byte()?;
                let size = section.leb()?;
                let mut part = Reader(section.take(size)?);
                if kind == SYMBOL_TABLE {
                    symbols = Some(read_symbols(&mut part, &imports)?);
                }
            }
        }
    }
    symbols
}

fn read_imports<'a>(r: &mut Reader<'a>, imports: &mut [Vec<&'a str>; IMPORT_KINDS]) -> Option<()> {
    for _ in 0..r.leb()? {
        r.name()?;
        let field = r.name()?;
        let kind = r.byte()?;
        imports.get_mut(usize::from(kind))?.push(field);
        match kind {
            0 => drop(r.leb()?),
            1 => {
                r.byte()?;
                r.limits()?;
            }
            2 => r.limits()?,
            3 => drop(r.take(2)?),
            _ => {
                r.byte()?;
                r.leb()?;
            }
        }
    }
    Some(())
}

fn read_symbols<'a>(
    r: &mut Reader<'a>,
    imports: &[Vec<&'a str>; IMPORT_KINDS],
) -> Option<Vec<WasmSymbol<'a>>> {
    let mut symbols = Vec::new();
    for _ in 0..r.leb()? {
        let kind = r.byte()?;
        let flags = r.leb()?;
        let undefined = flags & FLAG_UNDEFINED != 0;
        let name = match kind {
            // Data: always named; a defined one has its segment and extent.
            1 => {
                let name = r.name()?;
                if !undefined {
                    r.leb()?;
                    r.leb()?;
                    r.leb()?;
                }
                name
            }
            // Section symbols have no name.
            3 => {
                r.leb()?;
                continue;
            }
            // Function, global, tag, table: an undefined one is named by its
            // import unless the flag says the name follows.
            0 | 2 | 4 | 5 => {
                let index = r.leb()? as usize;
                if !undefined || flags & FLAG_EXPLICIT_NAME != 0 {
                    r.name()?
                } else {
                    let space = [0, 1, 3, 1, 4, 1][usize::from(kind)];
                    imports[space].get(index)?
                }
            }
            _ => return None,
        };
        symbols.push(WasmSymbol {
            name,
            undefined,
            function: kind == 0,
        });
    }
    Some(symbols)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    fn take(&mut self, len: u32) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(len as usize)?;
        self.0 = rest;
        Some(head)
    }

    fn leb(&mut self) -> Option<u32> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let byte = self.byte()?;
            value |= u32::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn name(&mut self) -> Option<&'a str> {
        let len = self.leb()?;
        std::str::from_utf8(self.take(len)?).ok()
    }

    fn limits(&mut self) -> Option<()> {
        let flags = self.leb()?;
        self.leb()?;
        if flags & 1 != 0 {
            self.leb()?;
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(id: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![id, body.len() as u8];
        out.extend_from_slice(body);
        out
    }

    fn object() -> Vec<u8> {
        let mut bytes = b"\0asm\x01\0\0\0".to_vec();
        // One memory import, then one function import.
        bytes.extend(section(
            2,
            b"\x02\x03env\x03mem\x02\x00\x01\x03env\x05js_fn\x00\x00",
        ));
        let table = b"\x04\
            \x00\x10\x00\
            \x00\x00\x01\x04main\
            \x01\x10\x04data\
            \x01\x00\x03own\x00\x00\x04";
        let mut linking = b"\x07linking\x02\x08".to_vec();
        linking.push(table.len() as u8);
        linking.extend_from_slice(table);
        bytes.extend(section(0, &linking));
        bytes
    }

    #[test]
    fn names_an_undefined_function_by_its_import() {
        let bytes = object();
        let symbols: Vec<_> = read(&bytes)
            .unwrap()
            .into_iter()
            .map(|s| (s.name, s.undefined, s.function))
            .collect();
        assert_eq!(
            symbols,
            [
                ("js_fn", true, true),
                ("main", false, true),
                ("data", true, false),
                ("own", false, false)
            ]
        );
    }

    #[test]
    fn a_cut_or_foreign_file_reads_as_nothing() {
        let bytes = object();
        for len in 0..bytes.len() {
            assert_eq!(read(&bytes[..len]), None, "cut at {len}");
        }
        assert_eq!(read(b"\x7fELF"), None);
    }
}
