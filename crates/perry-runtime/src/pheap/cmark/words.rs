//! The marker's `PHEAP_SABOTAGE` words: each takes one protection away.

pub const SAB_NOSTART: u16 = 1;
pub const SAB_NOYOUNGSNAP: u16 = 2;
pub const SAB_NOBORNMARK: u16 = 4;
pub const SAB_EARLYEND: u16 = 8;
pub const SAB_NOVALIDATE: u16 = 16;
/// The starting collection keeps the young-only scope of the logged root tables.
pub const SAB_YOUNGSCOPE: u16 = 32;
/// No closing step.
pub const SAB_NOCLOSE: u16 = 64;
/// A young collection inside a cycle closes the log (as before the fix).
pub const SAB_MINORDISARM: u16 = 128;
/// The hand-over drops every logged word.
pub const SAB_NOLOG: u16 = 256;
/// The marker does not follow the shape row a live cell names.
pub const SAB_NOROWS: u16 = 512;
/// `noweakread`: no weak read hands the marker its value ([`weak_read`]).
pub const SAB_NOWEAKLOG: u16 = 1024;
/// The starting collection does not report the slots of a cell it promotes.
/// The marker never scans such a cell (it is born marked), so the old cells
/// only it names stay white.
pub const SAB_NOPROMOSLOTS: u16 = 2048;

/// Malloc cells are ignored: not marked when named, at birth or by the
/// starting collection.
pub const SAB_NOMALLOC: u16 = 4096;

/// `noids`: the marker drops the handle ids it meets.
pub const SAB_NOIDS: u16 = 8192;

/// `nonotes`: the marker follows a row's words but leaves no carrier note.
pub const SAB_NONOTES: u16 = 16384;

/// The marker's `PHEAP_SABOTAGE` words. `scan::SABOTAGE_WORDS` lists them too:
/// a word that is not there ends the process.
pub const WORDS: [(&str, u16); 16] = [
    ("nostart", SAB_NOSTART),
    ("noyoungsnap", SAB_NOYOUNGSNAP),
    ("nobornmark", SAB_NOBORNMARK),
    ("earlyend", SAB_EARLYEND),
    ("novalidate", SAB_NOVALIDATE),
    ("youngscope", SAB_YOUNGSCOPE),
    ("noclose", SAB_NOCLOSE),
    ("minordisarm", SAB_MINORDISARM),
    ("nolog", SAB_NOLOG),
    ("norows", SAB_NOROWS),
    ("noweakread", SAB_NOWEAKLOG),
    ("noweaklog", SAB_NOWEAKLOG),
    ("nopromoslots", SAB_NOPROMOSLOTS),
    ("nomalloc", SAB_NOMALLOC),
    ("noids", SAB_NOIDS),
    ("nonotes", SAB_NONOTES),
];
