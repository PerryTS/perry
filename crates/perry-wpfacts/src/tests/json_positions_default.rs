//! JSON position classes (`solve::json_pos`) are on by default: ParseJSON
//! (ECMA-262 25.5.1) makes a fresh object for every JSON value, so a write
//! into one position of a parse is not read from another. And the for-in
//! path gate the classes rest on: a copy `r[k] = h.p[k]` in `for (k in
//! h.p)` whose receiver may be the holder `h` changes the path inside the
//! loop, so the next key may be read off another object's chain.
use super::*;

const CLASSES: &str = "class M { go() { return 1; } }\nclass S { go() { return 2; } }\nconst j: any = JSON.parse(process.argv[2]);\n";

fn reaches_with(src: &str, c: &str, cfg: FactsConfig) -> bool {
    let pf = facts_with(&format!("{CLASSES}{src}"), cfg);
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "go" && s.is_call)
        .collect();
    assert!(!v.is_empty(), "no .go call\n{}", pf.dump_text());
    v.iter()
        .any(|s| s.top || s.receivers.iter().any(|r| r.ends_with(&format!(":{c}"))))
}

const TWO_CHILDREN: &str = "j.a.x = new M();\nj.b.x.go();";

#[test]
fn positions_are_on_without_a_setting() {
    assert!(!reaches_with(TWO_CHILDREN, "M", FactsConfig::default()));
}

#[test]
fn control_positions_off_is_one_token_per_parse() {
    let off = FactsConfig {
        no_json_positions: true,
        ..FactsConfig::default()
    };
    assert!(reaches_with(TWO_CHILDREN, "M", off));
}

/// `ud.g` is the holder `h`: the copy of key `ext` replaces `h.ext` by its
/// own child, whose prototype `P` has a NON-enumerable `tag`. The copy of
/// the next key `tag` then reads `P.tag` (OrdinaryGet walks the chain): the
/// enumerable read of the first `h.ext` does not describe it.
const PATH_CHANGES: &str = "const P: any = {};
Object.defineProperty(P, \"tag\", { value: new M(), enumerable: false });
const h: any = j.a;
Object.setPrototypeOf(h.ext.ext, P);
const ud: any = {};
Object.assign(ud, { g: h });
for (const name in h.ext) { ud.g[name] = h.ext[name]; }
const out: any = Object.create(null);
out.v = h.tag;
out.v.go();";

#[test]
fn a_copy_whose_receiver_may_hold_the_path_reads_the_chain() {
    assert!(reaches_with(PATH_CHANGES, "M", FactsConfig::default()));
}

/// Negative control: the gate never sees the receiver meet the holder, so
/// the copy keeps the enumerable read and `h.tag` misses `P.tag`.
#[test]
fn sabotage_the_gate_stays_shut_and_the_chain_value_is_lost() {
    let cfg = FactsConfig {
        sabotage: Some("forinmeet".into()),
        ..FactsConfig::default()
    };
    assert!(!reaches_with(PATH_CHANGES, "M", cfg));
}

/// The children of a parsed object under keys no read names are own
/// enumerable properties (25.5.1 CreateDataProperty): a for-in lists their
/// keys (14.7.5.9) and the copy `w[k] = j.a[k]` carries them. `u` takes
/// the same children through `Object.assign` (20.1.2.1), so `w.zz` is
/// `u.zz` and the call reaches the M stored there.
#[test]
fn a_for_in_copy_carries_the_unnamed_children() {
    let src = "const u: any = {};
Object.assign(u, j.a);
u.zz.x = new M();
const w: any = {};
for (const k in j.a) w[k] = j.a[k];
w.zz.x.go();";
    assert!(reaches_with(src, "M", FactsConfig::default()));
}

/// The same through a second position: the for-in copy makes the unnamed
/// children of `j.a` children of `j.b`, which the copy of `j.b` reads.
#[test]
fn a_for_in_copy_into_another_position_carries_them() {
    let src = "const u: any = {};
Object.assign(u, j.a);
u.zz.x = new M();
for (const k in j.a) j.b[k] = j.a[k];
const w: any = {};
Object.assign(w, j.b);
w.zz.x.go();";
    assert!(reaches_with(src, "M", FactsConfig::default()));
}

/// The keys `Object.keys` lists are the same own keys: the read under one
/// of them finds the unnamed children.
#[test]
fn an_own_keys_walk_reads_the_unnamed_children() {
    let src = "const u: any = {};
Object.assign(u, j.a);
u.zz.x = new M();
const w: any = {};
for (const k of Object.keys(j.a)) w[k] = j.a[k];
w.zz.x.go();";
    assert!(reaches_with(src, "M", FactsConfig::default()));
}

/// Control: the children of another position stay apart through a for-in.
#[test]
fn control_a_for_in_copy_of_another_position_is_apart() {
    let src = "const u: any = {};
Object.assign(u, j.a);
u.zz.x = new M();
const w: any = {};
for (const k in j.b) w[k] = j.b[k];
w.zz.x.go();";
    assert!(!reaches_with(src, "M", FactsConfig::default()));
}
