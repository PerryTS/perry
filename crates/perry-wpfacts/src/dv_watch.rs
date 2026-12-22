//! R-DV-READONLY: a view's `.buffer` read whose value is only the buffer
//! argument of an intrinsic `new DataView(..)` does not observe the view's
//! buffer (`Model::ta_buffer_seen`, R-TA-VIEW) while that DataView is used
//! only to read.
//!
//! **Watch.** The generator gives a `new DataView(x.buffer, ..)` whose
//! callee is no program binding (`Gen::new_named` reaches `new_builtin`) one
//! watch, keyed by the node of its `.buffer` read (`Model::dv_buf_reads`).
//! That node is the argument and nothing else, so the ArrayBuffer value read
//! reaches only the construct (25.3.2.1: the DataView's
//! [[ViewedArrayBuffer]]). The `buffer` read of a typed array, Buffer or
//! DataView template into such a node records the template as a source of
//! the watch instead of marking it seen (`buffer_read`); the DataView
//! birth's template is the watch's (`Model::dv_of`, `born`).
//!
//! **Opening.** The watch opens, and every source is then marked exactly as
//! a plain `.buffer` read marks it, when the buffer may be reached through
//! the DataView or another callee:
//! - (a) the construct runs another callee (`construct`: a value the program
//!   stored over the global `DataView`, ⊤, a Proxy, a marker);
//! - (b) a key read, lookup or protocol touch of a DataView of the watch
//!   (`tok_read`) may name a key other than the read-only members `READS`
//!   (`Key::any()`, `set*`, `buffer`, `constructor`, `toString` open it);
//! - (c) a native runs with `this` = such a DataView under another member
//!   (`DataView.prototype.setUint8.call(dv, ..)`, the `buffer` getter's
//!   `.call(dv)`: `method`);
//! - (d) such a DataView reached unknown code (escaped; post-solve, `seen`);
//! - (e) a source was recorded but no DataView birth was (`unborn`): the
//!   construct ran where its birth was not tied to the watch.
//!
//! A summary instance's copy of the read node is the same watch
//! (`summary/bind.rs`), so every copy of the construct ties its births.
//!
//! While the watch is closed only GetViewValue (25.3.1.5: reads, never writes,
//! detaches, transfers or resizes) and the two Number getters run on the
//! DataView, so nothing can write, detach, transfer, resize or re-wrap the
//! buffer: the R-TA-VIEW exposure contract (`ta_elements`).
//!
//! `PERRY_FACTS_DV_READONLY=0` turns the rule off (every source is seen).
//! The negative control `PERRY_FACTS_SABOTAGE=dvreadonly` never opens a
//! watch. The dump prints one line per watch:
//! `# dv_watch module= offset= srcs= dvs= open=<reason>|closed`.
use crate::model::{BuiltinNs, Key, Model, NodeId, TmplId, Tok, TokKind};

/// The DataView members whose read, lookup or call keeps a watch closed:
/// the `get*` methods (GetViewValue) and the two Number getters.
pub(crate) const READS: &[&str] = &[
    "getInt8",
    "getUint8",
    "getInt16",
    "getUint16",
    "getInt32",
    "getUint32",
    "getFloat16",
    "getFloat32",
    "getFloat64",
    "getBigInt64",
    "getBigUint64",
    "byteLength",
    "byteOffset",
];

/// One `new DataView(x.buffer, ..)` site.
#[derive(Clone, Debug, Default)]
pub struct DvWatch {
    pub module: u32,
    pub offset: u32,
    /// The templates whose `.buffer` read fed the construct.
    pub srcs: Vec<TmplId>,
    /// The DataView templates born at the construct.
    pub dvs: Vec<TmplId>,
    /// Why the watch opened (the first reason), if it did.
    pub open: Option<&'static str>,
}

/// `PERRY_FACTS_DV_READONLY=0` turns the rule off.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_DV_READONLY").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// The generator: `arg` is the `.buffer` read node of a `new DataView`
/// whose callee is the intrinsic by name.
pub(crate) fn watch(m: &mut Model, arg: NodeId, module: u32, offset: u32) {
    if m.dv_readonly_off || m.dv_buf_reads.contains_key(&arg) {
        return;
    }
    let id = m.dv_watch.len() as u32;
    m.dv_watch.push(DvWatch {
        module,
        offset,
        ..Default::default()
    });
    m.dv_buf_reads.insert(arg, id);
}

/// `tok_read` of a key that may name `buffer` on template `tm` into `dst`:
/// true when a watch takes the read (the template is its source, not seen).
pub(crate) fn buffer_read(m: &mut Model, tm: TmplId, key: Key, dst: NodeId) -> bool {
    let Key::Named(_) = key else {
        return false;
    };
    let Some(&id) = m.dv_buf_reads.get(&dst) else {
        return false;
    };
    let w = &mut m.dv_watch[id as usize];
    if !w.srcs.contains(&tm) {
        w.srcs.push(tm);
    }
    true
}

/// The intrinsic DataView construct `call` made template `tm`.
pub(crate) fn born(m: &mut Model, call: u32, tm: TmplId) {
    let Some(&a) = m.calls[call as usize].args.first() else {
        return;
    };
    let Some(&id) = m.dv_buf_reads.get(&a) else {
        return;
    };
    let w = &mut m.dv_watch[id as usize];
    if !w.dvs.contains(&tm) {
        w.dvs.push(tm);
    }
    let first = *m.dv_of.entry(tm).or_insert(id);
    if first != id {
        // One template under two watches: each one's DataView may be the
        // other's, so neither stays closed.
        open(m, first, "shared-template");
        open(m, id, "shared-template");
    }
}

/// (a) `construct(call, t)`: a callee token runs a watched construct.
pub(crate) fn construct(m: &mut Model, call: u32, t: Tok) {
    if m.dv_buf_reads.is_empty() {
        return;
    }
    let Some(&a) = m.calls.get(call as usize).and_then(|c| c.args.first()) else {
        return;
    };
    let Some(&id) = m.dv_buf_reads.get(&a) else {
        return;
    };
    if !matches!(m.toks[t as usize], TokKind::Builtin(BuiltinNs::DataView)) {
        open(m, id, "callee");
    }
}

/// The watch of DataView token `t`, if any.
fn watch_of(m: &Model, t: Tok) -> Option<u32> {
    match m.toks[t as usize] {
        TokKind::Obj(tm, _) => m.dv_of.get(&tm).copied(),
        _ => None,
    }
}

/// (b) `tok_read` of `key` on token `t`.
pub(crate) fn key_read(m: &mut Model, t: Tok, key: Key) {
    let Some(id) = watch_of(m, t) else {
        return;
    };
    let ok = match key {
        Key::Named(a) => !m.is_internal_atom(a) && READS.contains(&m.atoms[a as usize].as_str()),
        Key::Any(_) => false,
    };
    if !ok {
        open(m, id, "key");
    }
}

/// (c) a native member `name` runs with `this` = token `t`.
pub(crate) fn method(m: &mut Model, t: Tok, name: Option<&str>) {
    let Some(id) = watch_of(m, t) else {
        return;
    };
    if !name.is_some_and(|n| READS.contains(&n)) {
        open(m, id, "native-this");
    }
}

fn open(m: &mut Model, id: u32, why: &'static str) {
    let w = &mut m.dv_watch[id as usize];
    if w.open.is_none() {
        w.open = Some(why);
    }
}

/// Post-solve: the sources of every open watch ((d): a DataView of the
/// watch escaped), with one dump line per watch.
pub(crate) fn seen(m: &Model, mut probe: Option<&mut Vec<String>>) -> Vec<TmplId> {
    let mut escaped = vec![false; m.dv_watch.len()];
    for t in 0..m.toks.len() as u32 {
        if let Some(id) = watch_of(m, t) {
            if m.is_escaped(t) {
                escaped[id as usize] = true;
            }
        }
    }
    let mut out = Vec::new();
    for (i, w) in m.dv_watch.iter().enumerate() {
        let unborn = !w.srcs.is_empty() && w.dvs.is_empty();
        let opened = w
            .open
            .or(escaped[i].then_some("escaped"))
            .or(unborn.then_some("unborn"));
        let opened = opened.filter(|_| !m.dv_readonly_off);
        if let Some(p) = probe.as_deref_mut() {
            p.push(format!(
                "# dv_watch module={} offset={} srcs={} dvs={} {}",
                w.module,
                w.offset,
                w.srcs.len(),
                w.dvs.len(),
                match opened {
                    Some(r) if m.dv_readonly_sabotage => format!("open={r} (sabotaged: closed)"),
                    Some(r) => format!("open={r}"),
                    None => "closed".to_string(),
                }
            ));
        }
        if opened.is_some() && !m.dv_readonly_sabotage {
            out.extend(w.srcs.iter().copied());
        }
    }
    out
}
