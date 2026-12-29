#[cfg(feature = "analyzer")]
use crate::{
    graph::{crate_of, temp_label},
    instructions::rx,
};
use anyhow::{Context, Result, bail};
#[cfg(feature = "analyzer")]
use std::collections::HashSet;
use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};
#[cfg(feature = "analyzer")]
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Leaf,
    AllocOnly,
    ThrowOnly,
    Reenters,
}
impl fmt::Display for Class {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Leaf => "Leaf",
            Self::AllocOnly => "AllocOnly",
            Self::ThrowOnly => "ThrowOnly",
            Self::Reenters => "Reenters",
        })
    }
}
impl FromStr for Class {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s {
            "Leaf" => Self::Leaf,
            "AllocOnly" => Self::AllocOnly,
            "ThrowOnly" => Self::ThrowOnly,
            "Reenters" => Self::Reenters,
            _ => bail!("invalid class {s}"),
        })
    }
}
/// Native-origin throws only. Program re-entry and caught transport add no origin.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ThrowClass {
    None,
    Core,
    Passes,
    #[default]
    Open,
}
impl fmt::Display for ThrowClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "none",
            Self::Core => "core",
            Self::Passes => "passes",
            Self::Open => "open",
        })
    }
}
impl FromStr for ThrowClass {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s {
            "none" => Self::None,
            "core" => Self::Core,
            "passes" => Self::Passes,
            "open" => Self::Open,
            _ => bail!("invalid throw class {s}"),
        })
    }
}
/// No source means the declaring entry's own argument. A source names the
/// entry whose argument was stored, and remains meaningful across calls.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PassSource {
    pub source: Option<String>,
    pub argument: u16,
}
impl fmt::Display for PassSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}",
            self.source.as_deref().unwrap_or("self"),
            self.argument
        )
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub class: Class,
    pub throws: bool,
    pub throw_class: ThrowClass,
    pub passes: std::collections::BTreeSet<PassSource>,
    /// A call can reach the birth of a native payload cell before it reaches a
    /// point that runs owed foreign releases (`native_births.rs`).
    pub births_native: bool,
}
impl Entry {
    pub fn throws_name(&self) -> &'static str {
        if self.throws { "yes" } else { "no" }
    }
}
impl Entry {
    /// A legacy test row or unknown body carries no useful origin bound.
    pub fn unknown(class: Class, throws: bool) -> Self {
        Self {
            class,
            throws,
            throw_class: ThrowClass::Open,
            passes: Default::default(),
            births_native: false,
        }
    }
    pub fn births_native_name(&self) -> &'static str {
        if self.births_native { "yes" } else { "no" }
    }
    pub fn passes_text(&self) -> String {
        if self.passes.is_empty() {
            "-".into()
        } else {
            self.passes
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",")
        }
    }
}
pub type Table = BTreeMap<String, Entry>;

#[cfg(feature = "analyzer")]
pub(crate) fn native_stems(root: &Path) -> Result<HashSet<String>> {
    let mut stems = HashSet::new();
    for krate in ["perry-runtime", "perry-stdlib"] {
        let dir = root.join("crates").join(krate).join("src");
        if !dir.is_dir() {
            continue;
        }
        for p in WalkDir::new(dir) {
            let p = p?;
            if p.file_type().is_file()
                && p.path()
                    .extension()
                    .is_some_and(|x| ["c", "cc", "cpp", "S"].iter().any(|y| x == *y))
            {
                if let Some(stem) = p.path().file_stem() {
                    stems.insert(stem.to_string_lossy().into_owned());
                }
            }
        }
    }
    Ok(stems)
}
#[cfg(feature = "analyzer")]
pub(crate) fn perry_object(obj: &str, stems: &HashSet<String>) -> bool {
    if let Some(krate) = crate_of(obj) {
        if !krate.starts_with("perry") {
            return false;
        }
    } else {
        let member = obj.rsplit(['/', '\\']).next().unwrap_or(obj);
        if !rx!(r"^[0-9a-f]+-(.+)\.(?:o|obj)$")
            .captures(member)
            .is_some_and(|c| stems.contains(&c[1]))
        {
            return false;
        }
    }
    true
}
#[cfg(feature = "analyzer")]
pub(crate) fn perry_member(obj: &str, name: &str, stems: &HashSet<String>) -> bool {
    perry_object(obj, stems) && exported_name(name)
}

#[cfg(feature = "analyzer")]
pub(crate) fn exported_name(name: &str) -> bool {
    !crate::instructions::starts(name, &["_R", "_ZN", "_Z", "__"]) && !temp_label(name)
}
#[cfg(feature = "analyzer")]
pub fn shadowed_symbols(root: &Path) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    for krate in std::fs::read_dir(root.join("crates"))? {
        let krate = krate?;
        if [
            "perry-runtime",
            "perry-stdlib",
            "perry-runtime-static",
            "perry-stdlib-static",
        ]
        .iter()
        .any(|s| krate.file_name() == *s)
        {
            continue;
        }
        let src = krate.path().join("src");
        if !src.is_dir() {
            continue;
        }
        for p in WalkDir::new(src) {
            let p = p?;
            if !p.file_type().is_file() || p.path().extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let bytes = std::fs::read(p.path())?;
            let text = String::from_utf8_lossy(&bytes);
            for c in rx!(r#"extern\s+"C(?:-unwind)?"\s+fn\s+(\w+)"#).captures_iter(&text) {
                out.insert(c[1].to_owned());
            }
        }
    }
    Ok(out)
}
pub fn read_table(path: &Path) -> Result<Table> {
    parse_table(&std::fs::read_to_string(path)?, &path.display().to_string())
}
/// Parse the `symbol class throws` rows of a table; `#` lines are comments.
pub fn parse_table(text: &str, label: &str) -> Result<Table> {
    let mut out = Table::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let parts: Vec<_> = line.split('\t').collect();
        if ![3, 6].contains(&parts.len()) || !["no", "yes"].contains(&parts[2]) {
            bail!("{label}:{}: malformed table row {line:?}", n + 1);
        }
        let class = parts[1]
            .parse()
            .with_context(|| format!("{label}:{}", n + 1))?;
        if out
            .insert(
                parts[0].into(),
                Entry {
                    class,
                    throws: parts[2] == "yes",
                    throw_class: if parts.len() == 6 {
                        parts[3].parse()?
                    } else {
                        ThrowClass::Open
                    },
                    passes: if parts.len() == 6 && parts[4] != "-" {
                        parts[4]
                            .split(',')
                            .map(|p| {
                                let (source, argument) =
                                    p.rsplit_once(':').context("passes needs source:argument")?;
                                if source.is_empty() {
                                    bail!("empty passes source");
                                }
                                Ok(PassSource {
                                    source: (source != "self").then(|| source.to_owned()),
                                    argument: argument.parse()?,
                                })
                            })
                            .collect::<Result<_>>()?
                    } else {
                        Default::default()
                    },
                    births_native: match parts.get(5) {
                        None | Some(&"no") => false,
                        Some(&"yes") => true,
                        Some(other) => bail!("{label}:{}: births_native {other:?}", n + 1),
                    },
                },
            )
            .is_some()
        {
            bail!("duplicate symbol {}", parts[0]);
        }
    }
    Ok(out)
}
pub(crate) fn table_text(table: &Table, target: &str, archives: &[PathBuf]) -> String {
    let mut text = include_str!("table-header.txt")
        .replace("{target}", target)
        .replace(
            "{archives}",
            &archives
                .iter()
                .map(|p| p.file_name().unwrap_or_default().to_string_lossy())
                .collect::<Vec<_>>()
                .join(" "),
        );
    for (name, row) in table {
        text.push_str(&format!(
            "{name}\t{}\t{}\t{}\t{}\t{}\n",
            row.class,
            row.throws_name(),
            row.throw_class,
            row.passes_text(),
            row.births_native_name()
        ));
    }
    text
}
pub fn write_table(table: &Table, target: &str, archives: &[PathBuf], out: &Path) -> Result<()> {
    let text = table_text(table, target, archives);
    let mut temp = out.as_os_str().to_owned();
    temp.push(".tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, out)?;
    Ok(())
}
