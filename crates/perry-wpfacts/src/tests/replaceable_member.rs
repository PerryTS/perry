//! `member = replaceable` on a prototype method's realm row
//! (`Intl.DurationFormat.prototype.format`, owner 2026-12-22): the runtime does
//! not lock the member (DEC 250), so no read of it is final and a store onto it
//! is a write, also through an unknown receiver or key. The rows of every other
//! `Intl` prototype declare no such thing.
use super::*;
use perry_abi::lock::{final_on, refuses, InstanceReads, LockHolder, LockKey, LockMutation};

fn member_key(holder: &str, name: &str) -> LockKey {
    let e = crate::builtins::members::realm_entry(holder).expect("a declared prototype");
    let image = e.own.iter().any(|o| o.key == name);
    crate::builtins::lock_key(lock(holder), holder, name, image)
}

fn lock(holder: &str) -> LockHolder {
    row_lock(crate::builtins::members::realm_entry(holder).expect("a declared prototype"))
        .expect("a locked prototype")
}

/// The lock a prototype's row declares (`lock = chain | own | name`).
fn row_lock(e: &perry_hir::realm_manifest::RealmEntry) -> Option<LockHolder> {
    let reads = [
        ("chain", InstanceReads::Chain),
        ("own", InstanceReads::Own),
        ("name", InstanceReads::Name),
    ];
    let (_, reads) = reads
        .into_iter()
        .find(|(kind, _)| e.facts.contains(&format!("\"lock\":\"{kind}\"")))?;
    Some(LockHolder::Runtime(reads))
}

/// Which prototypes the realm rows lock, and how their instances read them.
#[test]
fn the_rows_that_declare_a_lock() {
    use InstanceReads::{Chain, Name, Own};
    let mut expected = vec![
        ("Crypto", Chain),
        ("FormData", Name),
        ("Intl.DisplayNames", Chain),
        ("Intl.DurationFormat", Chain),
        ("Intl.ListFormat", Chain),
        ("Intl.PluralRules", Chain),
        ("Intl.RelativeTimeFormat", Chain),
        ("Intl.Segmenter", Chain),
        ("Request", Name),
        ("Response", Name),
        ("SubtleCrypto", Chain),
        ("Temporal.Duration", Own),
        ("Temporal.Instant", Own),
        ("Temporal.PlainDate", Own),
        ("Temporal.PlainDateTime", Own),
        ("Temporal.PlainMonthDay", Own),
        ("Temporal.PlainTime", Own),
        ("Temporal.PlainYearMonth", Own),
        ("Temporal.ZonedDateTime", Own),
        ("Uint8Array", Chain),
        ("WritableStream", Own),
        ("WritableStreamDefaultWriter", Own),
    ];
    let mut declared: Vec<_> = crate::native_effects::realm()
        .iter()
        .filter_map(|e| Some((e.name.strip_suffix(".prototype")?, row_lock(e)?)))
        .collect();
    expected.sort_by_key(|(name, _)| *name);
    declared.sort_by_key(|(name, _)| *name);
    let expected: Vec<_> = expected
        .into_iter()
        .map(|(name, reads)| (name, LockHolder::Runtime(reads)))
        .collect();
    assert_eq!(declared, expected);
}

fn key(service: &str, name: &str) -> LockKey {
    member_key(&format!("Intl.{service}.prototype"), name)
}

/// `crypto.subtle` is read through the property: the program replaces it. A
/// member every read answers by name is locked, and final.
#[test]
fn an_accessor_read_through_the_property_is_not_final() {
    let holder = "Crypto.prototype";
    let k = member_key(holder, "subtle");
    assert_eq!(k, LockKey::Replaceable);
    assert!(!final_on(lock(holder), k));
    for (holder, name) in [
        ("Request.prototype", "url"),
        ("Uint8Array.prototype", "toBase64"),
        ("Temporal.PlainDate.prototype", "year"),
    ] {
        let k = member_key(holder, name);
        assert_eq!(k, LockKey::Image, "{holder}.{name}");
        assert!(final_on(lock(holder), k), "{holder}.{name}");
    }
}

#[test]
fn only_duration_format_declares_replaceable_methods() {
    for name in ["format", "formatToParts", "resolvedOptions"] {
        let k = key("DurationFormat", name);
        assert_eq!(k, LockKey::Replaceable, "{name}");
        assert!(!final_on(lock("Intl.ListFormat.prototype"), k), "{name}");
        assert!(!refuses(
            lock("Intl.ListFormat.prototype"),
            k,
            LockMutation::Replace
        ));
    }
    assert_eq!(key("DurationFormat", "constructor"), LockKey::Constructor);
    assert_eq!(key("DurationFormat", "added"), LockKey::Absent);
    for (service, name) in [
        ("ListFormat", "format"),
        ("ListFormat", "formatToParts"),
        ("RelativeTimeFormat", "format"),
        ("PluralRules", "select"),
        ("Segmenter", "segment"),
        ("DisplayNames", "of"),
    ] {
        let k = key(service, name);
        assert_eq!(k, LockKey::Image, "{service}.{name}");
        assert!(
            final_on(lock("Intl.ListFormat.prototype"), k),
            "{service}.{name}"
        );
    }
}

/// What `P.format` holds where the program calls it through `.call`.
fn held(store: &str) -> Vec<String> {
    let pf = facts(&format!(
        r#"
        const P: any = (Intl as any).DurationFormat.prototype;
        const u: any = process.argv.length > 9 ? (globalThis as any)[process.argv[2]] : P;
        const k: any = process.argv[3];
        function mine(this: any, d: any): any {{ return d; }}
        {store}
        console.log(P.format.call(new (Intl as any).DurationFormat("en"), {{ hours: 1 }}));
        "#
    ));
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == "call").collect();
    assert_eq!(s.len(), 1, "{}", pf.dump_text());
    let mut out = s[0].receivers.clone();
    out.extend(s[0].top.then(|| "TOP".to_string()));
    out
}

const BUILTIN: &str = "Intl.DurationFormat.prototype.format";

#[test]
fn a_store_onto_a_replaceable_member_is_a_write() {
    let unwritten = held("");
    assert!(
        unwritten.iter().any(|r| r.contains(BUILTIN))
            && !unwritten.iter().any(|r| r == "TOP" || r.contains("mine")),
        "{unwritten:?}"
    );
    for store in [
        "P.format = mine;",
        "P[k] = mine;",
        "u.format = mine;",
        "u[k] = mine;",
        "Object.defineProperty(P, \"format\", { value: mine });",
        "Reflect.set(P, \"format\", mine);",
        "Object.assign(P, { format: mine });",
    ] {
        let after = held(store);
        assert!(
            after.iter().any(|r| r == "TOP" || r.contains("mine")),
            "{store} {after:?}"
        );
    }
}
