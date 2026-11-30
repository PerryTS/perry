//! Observational dump data. Never add constraints, nodes, tokens or proof inputs here.
//!
//! `trace` and `census` record during the solve, `capture` records the HIR
//! sites generation walks, and `collect` reads all of them back as the JSONL
//! section; `keyread` and `keysnap` are the read-outs that a set
//! `PERRY_WPF_KEYREAD` turns on, whatever its value.

mod capture;
mod census;
mod collect;
mod keyread;
mod keysnap;
mod trace;

pub(crate) use capture::{recorded, Capture};
pub(crate) use census::BirthCensus;
pub(crate) use collect::{collect, why_json};
pub(crate) use keyread::keyread;
pub(crate) use keysnap::keysnap_plan;
pub use keysnap::KeySnap;
pub(crate) use trace::Trace;

pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn nums<T: std::fmt::Display>(v: impl IntoIterator<Item = T>) -> String {
    format!(
        "[{}]",
        v.into_iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn opt(n: Option<u32>) -> String {
    n.map_or_else(|| "null".into(), |n| n.to_string())
}
fn strings(v: impl IntoIterator<Item = String>) -> String {
    format!(
        "[{}]",
        v.into_iter()
            .map(|x| quote(&x))
            .collect::<Vec<_>>()
            .join(",")
    )
}
