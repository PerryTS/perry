//! The marker's `PHEAP_SABOTAGE` words: each takes one protection away.

pub const SAB_NOSTART: u32 = 1;
pub const SAB_NOYOUNGSNAP: u32 = 2;
pub const SAB_NOBORNMARK: u32 = 4;
pub const SAB_EARLYEND: u32 = 8;
pub const SAB_NOVALIDATE: u32 = 16;
/// The starting collection keeps the young-only scope of the logged root tables.
pub const SAB_YOUNGSCOPE: u32 = 32;
/// No closing step.
pub const SAB_NOCLOSE: u32 = 64;
/// A young collection inside a cycle closes the log (as before the fix).
pub const SAB_MINORDISARM: u32 = 128;
/// The hand-over drops every logged word.
pub const SAB_NOLOG: u32 = 256;
/// The marker does not follow the shape row a live cell names.
pub const SAB_NOROWS: u32 = 512;
/// `noweakread`: no weak read hands the marker its value ([`weak_read`]).
pub const SAB_NOWEAKLOG: u32 = 1024;
/// The starting collection does not report the slots of a cell it promotes.
/// The marker never scans such a cell (it is born marked), so the old cells
/// only it names stay white.
pub const SAB_NOPROMOSLOTS: u32 = 2048;

/// Malloc cells are ignored: not marked when named, at birth or by the
/// starting collection.
pub const SAB_NOMALLOC: u32 = 4096;

/// `noids`: the marker drops the handle ids it meets.
pub const SAB_NOIDS: u32 = 8192;

/// `nonotes`: the marker follows a row's words but leaves no carrier note.
pub const SAB_NONOTES: u32 = 16384;

/// `noyoungholders`: the end judges old weak holders only.
pub const SAB_NOYOUNGHOLDERS: u32 = 1 << 16;
/// `noyoungpages`: a young collection ages pages the last cycle left unswept.
pub const SAB_NOYOUNGPAGES: u32 = 1 << 17;

/// `noyounglarge`: the sweep takes a young large run for dead.
pub const SAB_NOYOUNGLARGE: u32 = 1 << 18;
/// `noendlist`: the end forgets the remembered parents.
pub const SAB_NOENDLIST: u32 = 1 << 19;
/// `nosweptbase`: external bytes the sweep releases stay in the baseline.
pub const SAB_NOSWEPTBASE: u32 = 1 << 21;
/// `nogrowth`: the baseline holds the births of the cycle.
pub const SAB_NOGROWTH: u32 = 1 << 22;
/// `nopay`: external births do not pay for the sweep.
pub const SAB_NOPAY: u32 = 1 << 23;
/// `noforget`: the cached closures with captures are roots of the start.
pub const SAB_NOFORGET: u32 = 1 << 24;

/// `deadnames`: a look-up hands out a name whose cell the sweep will free.
pub const SAB_DEADNAMES: u32 = 1 << 25;
/// `oldrownote`: the notes of one cycle's rows are still there in the next.
pub const SAB_OLDROWNOTE: u32 = 1 << 26;
/// `nostartahead`: the start is asked for after the young collection only.
pub const SAB_NOSTARTAHEAD: u32 = 1 << 28;
/// `startages`: the start keeps the ages, so its new survivors stay young.
pub const SAB_STARTAGES: u32 = 1 << 27;
/// `fullroom`: a cycle takes as many births as there are old bytes.
pub const SAB_FULLROOM: u32 = 1 << 29;
/// `nobirthsweep`: a large birth takes new pages beside the unswept ones.
pub const SAB_NOBIRTHSWEEP: u32 = 1 << 30;
/// `leadall`: promoted bytes count as growth that goes on during the marking.
pub const SAB_LEADALL: u32 = 1 << 31;

/// The marker's `PHEAP_SABOTAGE` words. `scan::SABOTAGE_WORDS` lists them too:
/// a word that is not there ends the process.
/// `grownwords`: the marker does not read the store an array had before it grew. Its growth
/// logs the elements as well, so they are lost only with `nolog` beside it.
pub const SAB_GROWNWORDS: u32 = 1 << 15;
pub const WORDS: [(&str, u32); 32] = [
    ("grownwords", SAB_GROWNWORDS),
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
    ("noyoungholders", SAB_NOYOUNGHOLDERS),
    ("noyoungpages", SAB_NOYOUNGPAGES),
    ("noyounglarge", SAB_NOYOUNGLARGE),
    ("noendlist", SAB_NOENDLIST),
    ("nosweptbase", SAB_NOSWEPTBASE),
    ("nogrowth", SAB_NOGROWTH),
    ("nopay", SAB_NOPAY),
    ("noforget", SAB_NOFORGET),
    ("deadnames", SAB_DEADNAMES),
    ("oldrownote", SAB_OLDROWNOTE),
    ("nostartahead", SAB_NOSTARTAHEAD),
    ("startages", SAB_STARTAGES),
    ("fullroom", SAB_FULLROOM),
    ("nobirthsweep", SAB_NOBIRTHSWEEP),
    ("leadall", SAB_LEADALL),
];

/// More words, in a word of their own (`Cm::sab2`). None of them turns the plain word loop off.
///
/// `runslices`: a slice at every run (R-SLICE-PAGE taken away).
pub const S2_RUNSLICES: u32 = 1;
/// `hookslast`: a region's pages with hooks are swept after its others (R-HOOKS-FIRST).
pub const S2_HOOKSLAST: u32 = 2;
/// `bandofall`: the room is measured in the band of all bytes held (R-ROOM-BAND).
pub const S2_BANDOFALL: u32 = 4;
/// `dueheld`: a window before a full that is due already may double the heap (R-DUE-WINDOW).
pub const S2_DUEHELD: u32 = 8;
/// `plainrows`: the plain word loop takes every shape row for given.
pub const S2_PLAINROWS: u32 = 16;
/// To ask for a cell's mark gives an old cell to the starting marker (R-ASK; unit tests only).
pub const S2_ASKGIVES: u32 = 32;
/// The start gives the marker a weak pair's old value whatever it knows of the key (R-PAIR).
pub const S2_PAIRGIVES: u32 = 64;
/// A registry whose cleanup job is recorded is not given to the marker (R-JOB).
pub const S2_JOBSILENT: u32 = 128;
/// `recordgives`: the start gives the marker the edges of every handle record (R-RECORD-EDGES).
pub const S2_RECORDGIVES: u32 = 256;
/// `noidedges`: an id the marker meets brings no edges.
pub const S2_NOIDEDGES: u32 = 512;
/// `idsfree`: the birth of a handle id pays for no marking (R-ID-ROOM).
pub const S2_IDSFREE: u32 = 1024;
/// `idsfinal`: a registry without a free id does not collect first.
pub const S2_IDSFINAL: u32 = 2048;
/// `endunasked`: the check compares before the pairs of weak maps are judged.
pub const S2_ENDUNASKED: u32 = 4096;
/// `outsidewords`: the marker reads the words of every cell and nothing else (R-WORDS).
pub const S2_OUTSIDEWORDS: u32 = 8192;
/// `forgetsilent`: the state of an async resource drops its references without a log entry.
pub const S2_FORGETSILENT: u32 = 16384;
/// The marker takes an array it meets for one without references, whatever its layout
/// says (R-LEAF).
pub const S2_LEAFARRAYS: u32 = 1 << 15;
/// The plain word loop does not follow the row an object-meta cell names.
pub const S2_METAROWS: u32 = 1 << 16;
/// `emptywalk`: the carrier notes are taken from tables without an entry too (R-NOTE-GATE).
pub const S2_EMPTYWALK: u32 = 1 << 17;
/// `unsweptall`: every page of a region is unswept at the end, free ones too (R-UNSWEPT-HEADS).
pub const S2_UNSWEPTALL: u32 = 1 << 18;
/// The next four give the marker words of a cell that are no slots of it (R-SLOTS).
/// `overflowall`: the entries of an overflow table behind its length.
pub const S2_OVERFLOWALL: u32 = 1 << 19;
/// `paddingwords`: every word of a cell whose slots are taken one by one.
pub const S2_PADDINGWORDS: u32 = 1 << 20;
/// `countwords`: the words before the first slot, and the words of a cell without slots.
pub const S2_COUNTWORDS: u32 = 1 << 21;
/// `classtail`: the words behind the last slot, to the end of the cell's class.
pub const S2_CLASSTAIL: u32 = 1 << 22;
pub const S2_SLOTWORDS: u32 = S2_OVERFLOWALL | S2_PADDINGWORDS | S2_COUNTWORDS | S2_CLASSTAIL;
/// `growsilent`: a Map or Set that grows retires its store without a log entry.
pub const S2_GROWSILENT: u32 = 1 << 23;
/// `disposesilent`: a native handle is disposed of without a log entry.
pub const S2_DISPOSESILENT: u32 = 1 << 24;
/// `raiselogs`: an entry added to an overflow table logs what its room held (unit tests only).
pub const S2_RAISELOGS: u32 = 1 << 25;
/// `stackunasked`: the check does not ask which ids the end's own stack scan offers.
pub const S2_STACKUNASKED: u32 = 1 << 26;
/// `endunread`: a cycle ends without asking the young cells for their rows (R-END-READS-YOUNG).
pub const S2_ENDUNREAD: u32 = 1 << 27;
/// `exactnotes`: the exact trace after a cycle starts with the marker's carried notes.
pub const S2_EXACTNOTES: u32 = 1 << 28;
/// `oldunnoted`: a cell born old in a cycle does not note its row.
pub const S2_OLDUNNOTED: u32 = 1 << 29;
/// `fnrows`: a function is no carrier of the shape row it names.
pub const S2_FNROWS: u32 = 1 << 30;
/// `closestackonly`: the closing step of the exact end leaves a cell outside the page heap
/// that the stack names.
pub const S2_CLOSESTACKONLY: u32 = 1 << 31;
pub const WORDS2: [(&str, u32); 32] = [
    ("closestackonly", S2_CLOSESTACKONLY),
    ("fnrows", S2_FNROWS),
    ("endunread", S2_ENDUNREAD),
    ("exactnotes", S2_EXACTNOTES),
    ("oldunnoted", S2_OLDUNNOTED),
    ("stackunasked", S2_STACKUNASKED),
    ("unsweptall", S2_UNSWEPTALL),
    ("emptywalk", S2_EMPTYWALK),
    ("runslices", S2_RUNSLICES),
    ("hookslast", S2_HOOKSLAST),
    ("bandofall", S2_BANDOFALL),
    ("dueheld", S2_DUEHELD),
    ("plainrows", S2_PLAINROWS),
    ("askgives", S2_ASKGIVES),
    ("pairgives", S2_PAIRGIVES),
    ("jobsilent", S2_JOBSILENT),
    ("recordgives", S2_RECORDGIVES),
    ("noidedges", S2_NOIDEDGES),
    ("idsfree", S2_IDSFREE),
    ("idsfinal", S2_IDSFINAL),
    ("endunasked", S2_ENDUNASKED),
    ("outsidewords", S2_OUTSIDEWORDS),
    ("forgetsilent", S2_FORGETSILENT),
    ("leafarrays", S2_LEAFARRAYS),
    ("metarows", S2_METAROWS),
    ("overflowall", S2_OVERFLOWALL),
    ("paddingwords", S2_PADDINGWORDS),
    ("countwords", S2_COUNTWORDS),
    ("classtail", S2_CLASSTAIL),
    ("growsilent", S2_GROWSILENT),
    ("disposesilent", S2_DISPOSESILENT),
    ("raiselogs", S2_RAISELOGS),
];

/// The type of the objects of the page heap's own unit tests (`pheap::tests`), whose slots no
/// descriptor knows: the type table has no such row.
#[cfg(test)]
pub(crate) const MODEL_CELL_TYPE: u8 = crate::gc::GC_TYPE_MAX;
