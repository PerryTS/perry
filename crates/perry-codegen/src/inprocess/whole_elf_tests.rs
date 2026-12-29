//! Two ELF objects compared section by section: everything the linker, the
//! unwinder and the collector read, without the numbering of sections and
//! symbols and without the string tables.

use std::collections::{BTreeMap, BTreeSet, HashMap};

const SYMTAB: u32 = 2;
const STRTAB: u32 = 3;
const RELA: u32 = 4;
const NOBITS: u32 = 8;
const REL: u32 = 9;
const GROUP: u32 = 17;
const SYMTAB_SHNDX: u32 = 18;
const ADDRSIG: u32 = 0x6fff_4c03;
const MERGE: u64 = 0x10;
const LINK_ORDER: u64 = 0x80;

/// One difference: what differs, the section (or symbol) class, the detail.
pub(super) type Difference = (&'static str, String, String);

fn u16_at(b: &[u8], at: usize) -> u32 {
    u32::from(u16::from_le_bytes(
        b[at..at + 2].try_into().expect("2 bytes"),
    ))
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("4 bytes"))
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"))
}
fn text_at(strings: &[u8], at: u32) -> String {
    let rest = &strings[at as usize..];
    let end = rest
        .iter()
        .position(|b| *b == 0)
        .expect("a terminated name");
    String::from_utf8_lossy(&rest[..end]).into_owned()
}

struct Header {
    name: u32,
    kind: u32,
    flags: u64,
    offset: usize,
    size: usize,
    link: u32,
    info: u32,
    align: u64,
    entry: u64,
}

impl Header {
    fn data<'a>(&self, file: &'a [u8]) -> &'a [u8] {
        if self.kind == NOBITS {
            return &[];
        }
        &file[self.offset..self.offset + self.size]
    }
}

struct Symbol {
    name: String,
    bind: u8,
    kind: u8,
    other: u8,
    /// `SHN_UNDEF` is 0; `SHN_ABS` and `SHN_COMMON` keep their numbers.
    section: u32,
    value: u64,
    size: u64,
}

/// (offset, type, what it names, position there or addend)
type Relocation = (u64, u32, String, i64);

#[derive(PartialEq)]
struct Section {
    kind: u32,
    flags: u64,
    align: u64,
    entry: u64,
    size: usize,
    linked: String,
    /// A section group's signature, flags and members.
    group: Vec<String>,
    bytes: Vec<u8>,
    relocations: Vec<Relocation>,
}

struct Whole {
    /// `e_type`, `e_machine`, `e_flags`.
    header: (u32, u32, u32),
    order: Vec<String>,
    sections: BTreeMap<String, Section>,
    symbols: BTreeSet<String>,
}

fn read(file: &[u8]) -> Whole {
    assert!(
        file.starts_with(b"\x7fELF\x02\x01"),
        "a 64-bit little-endian ELF object"
    );
    let table = u64_at(file, 40) as usize;
    let header = |index: usize| {
        let h = &file[table + 64 * index..table + 64 * (index + 1)];
        Header {
            name: u32_at(h, 0),
            kind: u32_at(h, 4),
            flags: u64_at(h, 8),
            offset: u64_at(h, 24) as usize,
            size: u64_at(h, 32) as usize,
            link: u32_at(h, 40),
            info: u32_at(h, 44),
            align: u64_at(h, 48),
            entry: u64_at(h, 56),
        }
    };
    let first = header(0);
    let count = match u16_at(file, 60) as usize {
        0 => first.size,
        count => count,
    };
    let names = match u16_at(file, 62) {
        0xffff => first.link,
        index => index,
    };
    let headers: Vec<Header> = (0..count).map(header).collect();
    let names = headers[names as usize].data(file);

    // A section is its name, the section it is linked to and its rank among
    // the sections equal in both.
    let numbering = |h: &Header| matches!(h.kind, 0 | SYMTAB | STRTAB | SYMTAB_SHNDX | REL | RELA);
    let mut ranks: HashMap<String, usize> = HashMap::new();
    let mut keys: Vec<String> = Vec::new();
    for h in &headers {
        let mut key = text_at(names, h.name);
        if h.flags & LINK_ORDER != 0 {
            key = format!("{key} -> {}", text_at(names, headers[h.link as usize].name));
        }
        let rank = ranks.entry(key.clone()).or_default();
        *rank += 1;
        keys.push(format!("{key} #{rank}"));
    }

    let mut symbols = Vec::new();
    if let Some(table) = headers.iter().find(|h| h.kind == SYMTAB) {
        let strings = headers[table.link as usize].data(file);
        let wide = headers
            .iter()
            .find(|h| h.kind == SYMTAB_SHNDX)
            .map(|h| h.data(file));
        for (index, s) in table.data(file).as_chunks::<24>().0.iter().enumerate() {
            let section = match u16_at(s, 6) {
                0xffff => u32_at(wide.expect("extended section numbers"), 4 * index),
                section => section,
            };
            symbols.push(Symbol {
                name: text_at(strings, u32_at(s, 0)),
                bind: s[4] >> 4,
                kind: s[4] & 15,
                other: s[5],
                section,
                value: u64_at(s, 8),
                size: u64_at(s, 16),
            });
        }
    }
    let home = |s: &Symbol| match s.section {
        0 => "undefined".to_string(),
        0xfff1 => "absolute".to_string(),
        0xfff2 => "common".to_string(),
        section => keys[section as usize].clone(),
    };
    // What a relocation names. A local symbol is its position. A global one
    // is also its name (the linker may bind it elsewhere). In a mergeable
    // section the linker reads "section + addend" and "symbol" differently,
    // so the form stays part of the answer.
    let named = |index: usize, addend: i64| {
        let s = &symbols[index];
        let place = home(s);
        if s.bind != 0 {
            return (
                format!("{} (binding {}) in {place} at {}", s.name, s.bind, s.value),
                addend,
            );
        }
        let mergeable =
            s.section != 0 && s.section < 0xff00 && headers[s.section as usize].flags & MERGE != 0;
        if mergeable && s.kind != 3 {
            return (format!("a symbol at {} in {place}", s.value), addend);
        }
        (place, s.value as i64 + addend)
    };

    let mut relocations: HashMap<u32, Vec<Relocation>> = HashMap::new();
    for h in &headers {
        assert_ne!(h.kind, REL, "both targets use relocations with addends");
        if h.kind != RELA {
            continue;
        }
        let list = relocations.entry(h.info).or_default();
        for r in h.data(file).as_chunks::<24>().0 {
            let info = u64_at(r, 8);
            let (name, at) = named((info >> 32) as usize, u64_at(r, 16) as i64);
            list.push((u64_at(r, 0), info as u32, name, at));
        }
        // The order at one offset is part of the meaning, across offsets not.
        list.sort_by_key(|r| r.0);
    }

    let mut whole = Whole {
        header: (u16_at(file, 16), u16_at(file, 18), u32_at(file, 48)),
        order: Vec::new(),
        sections: BTreeMap::new(),
        symbols: BTreeSet::new(),
    };
    for (index, h) in headers.iter().enumerate() {
        if numbering(h) {
            continue;
        }
        let data = h.data(file);
        let mut group = Vec::new();
        let mut bytes = data.to_vec();
        if h.kind == GROUP {
            group.push(symbols[h.info as usize].name.clone());
            group.push(u32_at(data, 0).to_string());
            for member in data[4..].as_chunks::<4>().0 {
                let member = u32_at(member, 0) as usize;
                if !numbering(&headers[member]) {
                    group.push(keys[member].clone());
                }
            }
            bytes.clear();
        } else if h.kind == ADDRSIG {
            // Symbol numbers.
            bytes.clear();
        }
        let linked = match headers.get(h.link as usize) {
            Some(linked) if h.link != 0 && !numbering(linked) => keys[h.link as usize].clone(),
            Some(linked) if h.link != 0 => format!("a table of type {}", linked.kind),
            _ => String::new(),
        };
        whole.order.push(keys[index].clone());
        whole.sections.insert(
            keys[index].clone(),
            Section {
                kind: h.kind,
                flags: h.flags,
                align: h.align,
                entry: h.entry,
                size: if h.kind == GROUP || h.kind == ADDRSIG {
                    0
                } else {
                    h.size
                },
                linked,
                group,
                bytes,
                relocations: relocations.remove(&(index as u32)).unwrap_or_default(),
            },
        );
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for s in &symbols {
        // Assembler labels, section symbols and the null symbol are numbering.
        if s.name.is_empty() || s.name.starts_with(".L") || s.kind == 3 {
            continue;
        }
        let name = match s.name.strip_prefix('$') {
            Some(rest) if s.bind == 0 => format!("${}", &rest[..1]),
            _ => s.name.clone(),
        };
        let line = format!(
            "{name}: binding {} type {} other {} in {} at {} size {}",
            s.bind,
            s.kind,
            s.other,
            home(s),
            s.value,
            s.size
        );
        let rank = seen.entry(line.clone()).or_default();
        *rank += 1;
        whole.symbols.insert(format!("{line} #{rank}"));
    }
    whole
}

/// `.text.f #1` -> `.text`.
fn class(key: &str) -> String {
    let name = key.split(' ').next().unwrap_or_default();
    let end = name[1..].find('.').map_or(name.len(), |dot| dot + 1);
    name[..end].to_string()
}

pub(super) fn differences(direct: &[u8], assembly: &[u8]) -> Vec<Difference> {
    let (a, b) = (read(direct), read(assembly));
    let mut found: Vec<Difference> = Vec::new();
    if a.header != b.header {
        found.push((
            "header",
            String::new(),
            format!("{:?} | {:?}", a.header, b.header),
        ));
    }
    for key in a.order.iter().filter(|key| !b.sections.contains_key(*key)) {
        found.push((
            "only in the direct object",
            class(key),
            format!("{key} {} bytes", a.sections[key].size),
        ));
    }
    for key in b.order.iter().filter(|key| !a.sections.contains_key(*key)) {
        found.push((
            "only in the assembled object",
            class(key),
            format!("{key} {} bytes", b.sections[key].size),
        ));
    }
    let common = |order: &[String], other: &Whole| -> Vec<String> {
        order
            .iter()
            .filter(|key| other.sections.contains_key(*key))
            .cloned()
            .collect()
    };
    let (a_order, b_order) = (common(&a.order, &b), common(&b.order, &a));
    if let Some(at) = (0..a_order.len()).find(|i| a_order[*i] != b_order[*i]) {
        found.push((
            "order",
            class(&a_order[at]),
            format!("at {at}: {} | {}", a_order[at], b_order[at]),
        ));
    }
    // The order the linker concatenates one output section's inputs in.
    let classes: BTreeSet<String> = a_order.iter().map(|key| class(key)).collect();
    for c in classes {
        let of = |order: &[String]| -> Vec<String> {
            order
                .iter()
                .filter(|key| class(key) == c)
                .cloned()
                .collect()
        };
        if of(&a_order) != of(&b_order) {
            found.push(("order in its class", c, String::new()));
        }
    }
    for key in &a_order {
        let (x, y) = (&a.sections[key], &b.sections[key]);
        if x == y {
            continue;
        }
        let mut push = |what: &'static str, detail: String| {
            found.push((what, class(key), format!("{key}: {detail}")));
        };
        if x.kind != y.kind {
            push("type", format!("{:#x} | {:#x}", x.kind, y.kind));
        }
        if x.flags != y.flags {
            push("flags", format!("{:#x} | {:#x}", x.flags, y.flags));
        }
        if x.align != y.align {
            push("alignment", format!("{} | {}", x.align, y.align));
        }
        if x.entry != y.entry {
            push("entry size", format!("{} | {}", x.entry, y.entry));
        }
        if x.linked != y.linked {
            push("linked section", format!("{} | {}", x.linked, y.linked));
        }
        if x.group != y.group {
            push("group", format!("{:?} | {:?}", x.group, y.group));
        }
        if x.size != y.size {
            push("size", format!("{} | {}", x.size, y.size));
        } else if x.bytes != y.bytes {
            let at = (0..x.bytes.len())
                .find(|i| x.bytes[*i] != y.bytes[*i])
                .expect("a byte");
            let end = (at + 16).min(x.bytes.len());
            push(
                "bytes",
                format!(
                    "at {at}: {:02x?} | {:02x?}",
                    &x.bytes[at..end],
                    &y.bytes[at..end]
                ),
            );
        }
        if x.relocations.len() != y.relocations.len() {
            push(
                "relocation count",
                format!("{} | {}", x.relocations.len(), y.relocations.len()),
            );
        }
        if let Some((p, q)) = x
            .relocations
            .iter()
            .zip(&y.relocations)
            .find(|(p, q)| p != q)
        {
            push("relocation", format!("{p:?} | {q:?}"));
        }
    }
    let symbol_class = |line: &str| {
        if line.starts_with('$') {
            "mapping"
        } else {
            "named"
        }
        .to_string()
    };
    for line in a.symbols.difference(&b.symbols) {
        found.push((
            "symbol only in the direct object",
            symbol_class(line),
            line.clone(),
        ));
    }
    for line in b.symbols.difference(&a.symbols) {
        found.push((
            "symbol only in the assembled object",
            symbol_class(line),
            line.clone(),
        ));
    }
    found
}
