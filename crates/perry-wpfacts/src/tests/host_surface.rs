//! HOSTSURF H2: host-surface manifests in the solve, on a test provider
//! (`host_surface/t-dom.json`: no feather). The native-click shape proves
//! its member sites `host:*`; the soundness fixtures F1-F5 (HOSTSURF §5)
//! keep a written chain generic; a replaced global is the provider's;
//! an `open` member is unknown code; a timer runs its callback with the
//! global object and the spread arguments.

use super::*;

const T_DOM: &str = include_str!("host_surface/t-dom.json");

fn host_facts(src: &str) -> ProgramFacts {
    let host =
        crate::host::load(&[("t-dom.json", T_DOM)], "macos").expect("the test provider loads");
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

fn verdict(v: &Verdict) -> String {
    match v {
        Verdict::HostMember { nullable } => {
            format!("host:member{}", if *nullable { "?" } else { "" })
        }
        Verdict::HostGet { nullable } => format!("host:get{}", if *nullable { "?" } else { "" }),
        Verdict::HostSet { nullable } => format!("host:set{}", if *nullable { "?" } else { "" }),
        v => format!("{v:?}"),
    }
}

/// (key, call, verdict) of every site with one of `keys`, in source order.
fn sites(pf: &ProgramFacts, keys: &[&str]) -> Vec<(String, bool, String)> {
    let mut v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| keys.contains(&s.key.as_str()))
        .collect();
    v.sort_by_key(|s| s.byte_offset);
    v.iter()
        .map(|s| (s.key.clone(), s.is_call, verdict(&s.verdict)))
        .collect()
}

const NATIVE_CLICK: &str = r#"
const doc = globalThis.document;
const increment = doc.getElementById('increment');
const update = doc.getElementById('update');
const reorder = doc.getElementById('reorder');
const rebuild = doc.getElementById('rebuild');
const status = doc.getElementById('status');
const benchmarkState = doc.getElementById('benchmark-state');
const records = doc.getElementById('records');
const rows: any[] = [];
const cells: any[] = [];
let count = 0;
increment.addEventListener('click', () => { count++; status.textContent = 'count ' + count; });
update.addEventListener('click', () => {
  for (let k = 0; k < cells.length; k++) { cells[k].textContent = 'u' + k; }
  benchmarkState.textContent = 'updated';
});
reorder.addEventListener('click', () => { for (let i = rows.length - 1; i >= 0; i--) { records.appendChild(rows[i]); } });
rebuild.addEventListener('click', () => {
  for (let i = 0; i < rows.length; i++) { records.removeChild(rows[i]); }
  rows.length = 0;
  cells.length = 0;
  for (let i = 0; i < 10; i++) {
    const row = doc.createElement('article');
    const cell = doc.createElement('p');
    row.appendChild(cell);
    cell.textContent = 'r' + i;
    rows.push(row);
    cells.push(cell);
    records.appendChild(row);
  }
});
for (let i = 0; i < 10; i++) {
  const row = doc.createElement('article');
  const cell = doc.createElement('p');
  row.appendChild(cell);
  cell.textContent = 'c' + i;
  rows.push(row);
  cells.push(cell);
}
for (let i = 0; i < rows.length; i++) { records.appendChild(rows[i]); }
"#;

const MEMBERS: &[&str] = &[
    "document",
    "getElementById",
    "createElement",
    "appendChild",
    "removeChild",
    "addEventListener",
];

/// HOSTSURF §4 on the test provider: 22 member sites, 21 host:member (the
/// receivers of getElementById results are nullable) + 1 host:get; the 5
/// textContent stores are host:set.
#[test]
fn the_native_click_shape_proves_its_host_sites() {
    let pf = host_facts(NATIVE_CLICK);
    let all = sites(&pf, MEMBERS);
    let dump = || pf.dump_text();
    assert_eq!(all.len(), 22, "{all:#?}\n{}", dump());
    let get: Vec<_> = all.iter().filter(|s| s.2 == "host:get").collect();
    assert_eq!(get.len(), 1, "{all:#?}");
    assert_eq!(get[0].0, "document");
    let member = all
        .iter()
        .filter(|s| s.2.starts_with("host:member"))
        .count();
    assert_eq!(member, 21, "{all:#?}\n{}", dump());
    let sets = sites(&pf, &["textContent"]);
    assert_eq!(sets.len(), 5, "{sets:#?}");
    assert!(
        sets.iter().all(|s| s.2.starts_with("host:set")),
        "{sets:#?}\n{}",
        dump()
    );
}

/// No manifest: the same program proves no host site (perry's realm has no
/// `document`).
#[test]
fn without_a_manifest_no_site_is_host() {
    let module = perry_parser::parse_typescript(NATIVE_CLICK, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(
        sites(&pf, MEMBERS)
            .iter()
            .all(|s| !s.2.starts_with("host:"))
    );
}

/// F1: a program method on `HTMLElement.prototype` (through the interface
/// object, and through Object.getPrototypeOf twice): no appendChild site of
/// an HTMLElement receiver is the host's member; the program's body runs.
#[test]
fn f1_a_program_method_on_a_host_prototype_is_no_host_member() {
    for set in [
        "HTMLElement.prototype.appendChild = append;",
        "Object.getPrototypeOf(Object.getPrototypeOf(doc.createElement('p'))).appendChild = append;",
    ] {
        let src = format!(
            r#"
const doc = globalThis.document;
let logged = 0;
function append(n: any) {{ logged++; return n; }}
{set}
const records = doc.getElementById('records');
const row = doc.createElement('article');
const cell = doc.createElement('p');
row.appendChild(cell);
records.appendChild(row);
console.log(logged);
"#
        );
        let pf = host_facts(&src);
        let s = sites(&pf, &["appendChild"]);
        assert!(
            s.iter().filter(|s| s.1).all(|s| !s.2.starts_with("host:")),
            "{set}: {s:#?}\n{}",
            pf.dump_text()
        );
    }
}

/// F2: a store under an unknown key onto a host prototype: every host
/// verdict over that chain drops.
#[test]
fn f2_an_unknown_key_store_onto_a_host_prototype_drops_its_chain() {
    let pf = host_facts(
        r#"
const doc = globalThis.document;
const k = String(Math.random());
(Object.getPrototypeOf(doc) as any)[k] = function () { return 1; };
const a = doc.getElementById('a');
const b = doc.createElement('p');
"#,
    );
    let s = sites(&pf, &["getElementById", "createElement"]);
    assert_eq!(s.len(), 2);
    assert!(
        s.iter().all(|s| !s.2.starts_with("host:")),
        "{s:#?}\n{}",
        pf.dump_text()
    );
}

/// F3: an own expando on one instance: that receiver's site takes the
/// program function; another instance's site stays the host's member.
#[test]
fn f3_an_own_expando_moves_one_instance_only() {
    let pf = host_facts(
        r#"
const doc = globalThis.document;
const mine = doc.createElement('p');
const other = doc.createElement('p');
mine.appendChild = function (n: any) { return n; };
const c = doc.createElement('p');
mine.appendChild(c);
other.appendChild(c);
"#,
    );
    let s: Vec<_> = sites(&pf, &["appendChild"])
        .into_iter()
        .filter(|s| s.1)
        .collect();
    assert_eq!(s.len(), 2, "{s:#?}");
    assert!(!s[0].2.starts_with("host:"), "{s:#?}");
    assert_eq!(s[1].2, "host:member", "{s:#?}\n{}", pf.dump_text());
}

/// F4: `Object.setPrototypeOf(row, other)`: no host verdict on the row.
#[test]
fn f4_a_relinked_instance_has_no_host_verdict() {
    let pf = host_facts(
        r#"
const doc = globalThis.document;
const row = doc.createElement('p');
Object.setPrototypeOf(row, { appendChild(n: any) { return n; } });
row.appendChild(doc.createElement('p'));
"#,
    );
    let s: Vec<_> = sites(&pf, &["appendChild"])
        .into_iter()
        .filter(|s| s.1)
        .collect();
    assert!(s.iter().all(|s| !s.2.starts_with("host:")), "{s:#?}");
}

/// F5: a listener stores a program object into a cell's expando; read back
/// through getElementById (the pool keeps the appended cell), the value is
/// there: no value is lost.
#[test]
fn f5_a_value_kept_on_a_host_object_flows_through_the_pool() {
    let pf = host_facts(
        r#"
const doc = globalThis.document;
const records = doc.getElementById('records');
const cell = doc.createElement('p');
records.appendChild(cell);
records.addEventListener('click', () => { (cell as any).data = { tag: 7 }; });
const back = doc.getElementById('cell');
console.log((back as any).data.tag);
"#,
    );
    let tag = pf
        .sites
        .iter()
        .find(|s| s.key == "tag")
        .expect("the .tag read");
    assert!(
        tag.receivers.iter().any(|r| r.contains("__AnonShape_")),
        "{:?}\n{}",
        tag.receivers,
        pf.dump_text()
    );
    assert!(!matches!(tag.verdict, Verdict::Dead), "{:?}", tag.verdict);
}

/// Decision (a): `console` replaced by the provider: `console.log` is the
/// provider's member (open: unknown code), not perry's Console model.
#[test]
fn a_replaced_console_is_the_providers() {
    let pf = host_facts("console.log('x');\n");
    let s = sites(&pf, &["log"]);
    assert!(!s.is_empty());
    assert!(s.iter().all(|s| s.2 != "NativeMember"), "{s:#?}");
}

/// §2.5 / decision (d): a program call reaching an open member is a ⊤
/// seed; the stop names the member.
#[test]
fn an_open_member_is_unknown_code_named_by_the_stop() {
    let module = perry_parser::parse_typescript("const o = { k: 1 };\nconsole.log(o);\n", "t.ts")
        .expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let host = crate::host::load(&[("t-dom.json", T_DOM)], "macos").unwrap();
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let blocks = crate::topstop::take_captured();
    assert!(
        blocks.iter().any(|b| b.contains("t-dom:console.log")),
        "{blocks:#?}"
    );
}

/// Open members with the stop off: the solve goes on. A load through an
/// open getter on a host instance (`Node.prototype.nodeValue`) reads the
/// ⊤ seed that names the getter, never the effect interpreter; a call of
/// an open method (`console.log`) and a store through an open setter take
/// the unknown callee's and the undeclared setter's paths. No panic.
const OPEN_MEMBERS: &str = r#"
const d = globalThis.document;
const e = d.getElementById('x');
const v: any = e.nodeValue;
console.log(v.probe);
e.nodeValue = 'n';
const o = { k: 1 };
const r: any = console.log(o);
console.log(r.rk, o.k);
"#;

#[test]
fn open_members_with_the_stop_off_are_named_seeds() {
    let module = perry_parser::parse_typescript(OPEN_MEMBERS, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let host = crate::host::load(&[("t-dom.json", T_DOM)], "macos").unwrap();
    let mut cfg = FactsConfig {
        host: Some(host),
        diagnostics: true,
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let site = |k: &str| {
        pf.sites
            .iter()
            .find(|s| s.key == k)
            .unwrap_or_else(|| panic!(".{k}: {}", pf.dump_text()))
    };
    assert!(site("probe").top, "{}", pf.dump_text());
    assert!(site("rk").top, "{}", pf.dump_text());
    let named = pf
        .diagnostics
        .iter()
        .flat_map(|d| d.1.iter())
        .any(|l| l.contains("host member t-dom:Node.prototype.nodeValue.<get> is open"));
    assert!(named, "{:#?}", pf.diagnostics);
}

/// The same getter with the stop on: the stop names it (no console call
/// before it: that one stops first).
#[test]
fn an_open_getter_is_named_by_the_stop() {
    let src = "const e = globalThis.document.getElementById('x');\nconst v: any = e.nodeValue;\nv.probe = 1;\n";
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let host = crate::host::load(&[("t-dom.json", T_DOM)], "macos").unwrap();
    let mut cfg = FactsConfig {
        host: Some(host),
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let blocks = crate::topstop::take_captured();
    assert!(
        blocks
            .iter()
            .any(|b| b.contains("t-dom:Node.prototype.nodeValue.<get>")),
        "{blocks:#?}"
    );
}

/// Decisions (b), (c): `setTimeout(f, t, a, b)` with the provider's timer:
/// f runs with the global object as `this` and a, b as its parameters.
#[test]
fn a_provider_timer_calls_back_with_global_and_spread() {
    let pf = host_facts(
        r#"
const a = { ka: 1 };
const b = { kb: 2 };
setTimeout(function (this: any, x: any, y: any) { console.log(x.ka, y.kb, this.document); }, 0, a, b);
"#,
    );
    let ka = pf
        .sites
        .iter()
        .find(|s| s.key == "ka" && !s.receivers.is_empty());
    let kb = pf
        .sites
        .iter()
        .find(|s| s.key == "kb" && !s.receivers.is_empty());
    assert!(ka.is_some() && kb.is_some(), "{}", pf.dump_text());
    assert!(!ka.unwrap().top && !kb.unwrap().top, "{}", pf.dump_text());
    let doc = pf
        .sites
        .iter()
        .find(|s| s.key == "document")
        .expect("this.document");
    assert_eq!(verdict(&doc.verdict), "host:get", "{}", pf.dump_text());
}

/// A manifest for another target is refused (decision f).
#[test]
fn a_manifest_of_another_target_is_refused() {
    let e = crate::host::load(&[("t-dom.json", T_DOM)], "ios").unwrap_err();
    assert!(e.iter().any(|e| e.contains("not for target ios")), "{e:#?}");
}

/// Feather's step-3 manifest, when `PERRY_HOST_SURFACE_STEP3` names it
/// (`target` from `PERRY_HOST_SURFACE_TARGET`, default macos): loaded
/// against perry's own realm table; the errors are printed.
#[test]
fn feather_step3_loads_against_perrys_realm() {
    let Some(path) = std::env::var_os("PERRY_HOST_SURFACE_STEP3") else {
        return;
    };
    let target = std::env::var("PERRY_HOST_SURFACE_TARGET").unwrap_or_else(|_| "macos".into());
    let text = std::fs::read_to_string(&path).unwrap();
    match crate::host::load(&[(path.to_str().unwrap(), &text)], &target) {
        Ok(_) => eprintln!("STEP3 {target}: 0 errors"),
        Err(es) => {
            eprintln!("STEP3 {target}: {} errors", es.len());
            for e in &es {
                eprintln!("STEP3ERR {e}");
            }
        }
    }
}

/// An interface object's [[Prototype]] is the parent its declaration
/// names (`Function.prototype`), not its own `prototype` object.
#[test]
fn an_interface_objects_prototype_is_its_declared_parent() {
    let pf = host_facts("const D = globalThis.Document;\nObject.getPrototypeOf(D).xx;\n");
    let xx = pf
        .sites
        .iter()
        .find(|s| s.key == "xx")
        .expect("the .xx read");
    assert!(
        xx.receivers.iter().any(|r| r == "native:Function"),
        "{:?}\n{}",
        xx.receivers,
        pf.dump_text()
    );
    assert!(
        xx.receivers.iter().all(|r| !r.contains("Document")),
        "{:?}",
        xx.receivers
    );
}

mod host_construct;
mod stores_interface;
mod util_format;

/// A writer reads one computed key and stores under another on the actual
/// arguments of the call. Calling the destination reaches only that source.
#[test]
fn declared_store_uses_the_calls_source_and_destination_keys() {
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        r#"[{"stores":{"src":{"root":{"arg":0},"steps":[{"field_arg":1}]},"dst":{"root":{"arg":2},"steps":[{"field_arg":3}]}}},{"returns":{"prim":["undefined"]}}]"#,
    );
    for (called, expected) in [("run", [true, false]), ("skip", [false, true])] {
        let src = format!(
            r#"
            const marks = {{ chosen: 1, ignored: 2 }};
            const choices = {{ a: () => marks.chosen, b: () => marks.ignored }};
            const destination: any = {{ skip: choices.b }};
            console.error(choices, 'a', destination, 'run');
            destination.{called}();
        "#
        );
        let host = crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap();
        let ast = perry_parser::parse_typescript(&src, "keys.ts").unwrap();
        let hir = perry_hir::lower_module(&ast, "keys", "keys.ts").unwrap();
        let cfg = FactsConfig {
            host: Some(host),
            ..Default::default()
        };
        let facts = compute(&[("keys.ts".into(), &hir)], &cfg);
        assert!(facts.body_reach.complete);
        let reached = ["chosen", "ignored"].map(|key| {
            facts.sites.iter().any(|site| {
                site.key == key
                    && !site.is_call
                    && !site.receivers.is_empty()
                    && site.verdict != Verdict::Dead
            })
        });
        assert_eq!(reached, expected, "{called}");
    }
}

/// A computed [[Set]] on the program-selected event map joins an existing
/// layout field. The request keeps its birth value at the other key.
#[test]
fn declared_store_joins_an_incoming_message_layout_slot() {
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        r#"[{"stores":{"src":{"root":{"arg":2},"steps":[]},"dst":{"root":{"arg":0},"steps":[{"field":"_events"},{"field_arg":1}]}}},{"returns":{"prim":["undefined"]}}]"#,
    );
    let src = r#"
        import * as http from "node:http";
        function original() {}
        function cb() {}
        const req: any = new http.IncomingMessage(original as any);
        const ee = { _events: req };
        console.error(ee, 'socket', cb);
        req.socket.checkSocket;
        req.client.checkClient;
    "#;
    let host = crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap();
    let facts = facts_with(
        src,
        FactsConfig {
            host: Some(host),
            ..Default::default()
        },
    );
    let socket = site(&facts, "checkSocket");
    let client = site(&facts, "checkClient");
    for s in [socket, client] {
        assert!(
            !s.top && s.receivers.iter().any(|r| r.contains("original")),
            "{s:?}"
        );
    }
    assert!(
        socket.receivers.iter().any(|r| r.contains("cb")),
        "{socket:?}"
    );
    assert!(
        !client.receivers.iter().any(|r| r.contains("cb")),
        "{client:?}"
    );
}

/// A fresh store source can contain a value from the writer invocation.
/// Swapping its argument changes the only callback the indexed read can call.
#[test]
fn computed_store_keeps_the_declared_fresh_array_operand() {
    let source = r#"
        const marks = { first: 1, second: 2 };
        const target: any = {};
        console.error(target, () => marks.first, () => marks.second, 'list');
        target.list[0]();
    "#;
    for (argument, expected) in [(1, [true, false]), (2, [false, true])] {
        let effects = r#"[{"stores":{"src":{"fresh":{"proto":"perry-realm:Array.prototype","elems":[{"slot":{"root":{"arg":INDEX}}}]}},"dst":{"root":{"arg":0},"steps":[{"field_arg":3}]}}},{"returns":{"prim":["undefined"]}}]"#
            .replace("INDEX", &argument.to_string());
        let manifest = T_DOM.replace(
            r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
            &effects,
        );
        let host = crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap();
        let facts = facts_with(
            source,
            FactsConfig {
                host: Some(host),
                ..Default::default()
            },
        );
        assert!(facts.body_reach.complete);
        let reached = ["first", "second"].map(|key| {
            facts.sites.iter().any(|site| {
                site.key == key
                    && !site.is_call
                    && !site.receivers.is_empty()
                    && site.verdict != Verdict::Dead
            })
        });
        assert_eq!(reached, expected);
    }
}

/// A provider's manifest spells a realm prototype `perry-realm:X`: a new view
/// over the `.buffer` of a view it declares owns no bytes either.
#[test]
fn a_view_over_a_provider_declared_views_buffer_is_no_owner() {
    let source = r#"
        const target: any = {};
        console.error(target, 1, 2, 'list');
        const all = new Uint8Array(target.list.buffer);
        console.log(all[0]);
    "#;
    for proto in ["Uint8Array", "BigInt64Array", "Buffer", "DataView"] {
        let effects = r#"[{"stores":{"src":{"fresh":{"proto":"perry-realm:PROTO.prototype"}},"dst":{"root":{"arg":0},"steps":[{"field_arg":3}]}}},{"returns":{"prim":["undefined"]}}]"#
            .replace("PROTO", proto);
        let manifest = T_DOM.replace(
            r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
            &effects,
        );
        let host = crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap();
        let facts = facts_with(
            source,
            FactsConfig {
                host: Some(host),
                diagnostics: true,
                ..Default::default()
            },
        );
        let head = format!("offset={} ", source.find("all[0]").unwrap() + 1);
        let line = facts
            .rep_probe
            .iter()
            .find(|l| l.starts_with("# ta_element ") && l.contains(&head));
        let line = line.unwrap_or_else(|| panic!("{proto}: no site"));
        assert!(
            line.ends_with("refused=receiver:not-owner"),
            "{proto}: {line}"
        );
    }
}
mod clone_value;
mod legacy_props;

#[test]
fn get_once_reuses_the_value_of_the_selected_getter() {
    let source = r#"
        const marks = { chosen: 1, other: 2 };
        const target: any = {};
        const input = {
            get chosen() { return () => marks.chosen; },
            get other() { return () => marks.other; },
        };
        console.error(input, 'chosen', target);
        target.left();
        target.right();
    "#;
    let effects = r#"[
        {"get_once":{"root":{"arg":0},"steps":[{"field_arg":1}]}},
        {"stores":{"src":{"root":{"local":0},"steps":[]},"dst":{"root":{"arg":2},"steps":[{"field":"left"}]}}},
        {"stores":{"src":{"root":{"local":0},"steps":[]},"dst":{"root":{"arg":2},"steps":[{"field":"right"}]}}},
        {"returns":{"prim":["undefined"]}}
    ]"#;
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        effects,
    );
    let host = crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap();
    let facts = facts_with(
        source,
        FactsConfig {
            host: Some(host),
            ..Default::default()
        },
    );
    assert!(facts.body_reach.complete);
    let reached = ["chosen", "other"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key
                && !site.is_call
                && !site.receivers.is_empty()
                && site.verdict != Verdict::Dead
        })
    });
    assert_eq!(reached, [true, false]);
}

#[test]
fn declared_array_literals_keep_their_own_positional_elements() {
    let source = r#"
        const marks = { first: 1, second: 2, third: 3 };
        const target: any = {};
        console.error(target, () => marks.first, () => marks.second, () => marks.third);
        target.left[1]();
        target.right[0]();
    "#;
    let effects = perry_runtime_manifest::realm_source::effects::parse_text(
        r#"{
        stores(array(arg(1), arg(2)) -> field(arg(0), left));
        stores(array(arg(3), arg(1)) -> field(arg(0), right));
        returns(prim(undefined))
    }"#,
    )
    .unwrap();
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        &effects,
    );
    let host = crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap();
    let facts = facts_with(
        source,
        FactsConfig {
            host: Some(host),
            ..Default::default()
        },
    );
    let reached = ["first", "second", "third"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key
                && !site.is_call
                && !site.receivers.is_empty()
                && site.verdict != Verdict::Dead
        })
    });
    assert_eq!(reached, [false, true, true]);
}

#[test]
fn declared_listener_insertion_calls_the_method_on_the_bound_value() {
    let source = r#"
        const marks = { pushed: 1, prepended: 2, called: 3 };
        const input = {
            saved: {
                push(cb) { marks.pushed; cb(); },
                unshift(cb) { marks.prepended; cb(); },
            }
        };
        console.error(input, () => marks.called);
    "#;
    for (method, expected) in [
        ("push", [true, false, true]),
        ("unshift", [false, true, true]),
    ] {
        let effects = perry_runtime_manifest::realm_source::effects::parse_text(&format!(
            "{{ get_once(field(arg(0), saved)); {method}(local(0), arg(1)); returns(prim(undefined)) }}"
        )).unwrap();
        let manifest = T_DOM.replace(
            r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
            &effects,
        );
        let host = crate::host::load(&[("t-dom.json", &manifest)], "macos").unwrap();
        let facts = facts_with(
            source,
            FactsConfig {
                host: Some(host),
                ..Default::default()
            },
        );
        let reached = ["pushed", "prepended", "called"].map(|key| {
            facts.sites.iter().any(|site| {
                site.key == key
                    && !site.is_call
                    && !site.receivers.is_empty()
                    && site.verdict != Verdict::Dead
            })
        });
        assert_eq!(reached, expected);
    }
}

#[test]
fn declared_arm_installs_the_setter_only_for_a_matching_bound_value() {
    let effects = perry_runtime_manifest::realm_source::effects::parse_text(
        r#"{
        get_once(field(arg(0), value));
        when(local(0), undefined, { stores(arg(1) -> field(arg(0), slot)); });
        returns(prim(undefined))
    }"#,
    )
    .unwrap();
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        &effects,
    );
    for (value, expected) in [("undefined", true), ("[]", false), ("() => 0", false)] {
        let host = crate::host::load(&[("arm.json", &manifest)], "macos").unwrap();
        let source = format!(
            r#"
            const marks = {{ setterRan: 1 }};
            const obj = {{
                value: {value},
                set slot(ignored) {{ marks.setterRan; }}
            }};
            console.error(obj, 42);
        "#
        );
        let facts = facts_with(
            &source,
            FactsConfig {
                host: Some(host),
                ..Default::default()
            },
        );
        assert!(facts.body_reach.complete);
        let ran = facts.sites.iter().any(|site| {
            site.key == "setterRan" && !site.receivers.is_empty() && site.verdict != Verdict::Dead
        });
        assert_eq!(ran, expected, "{value}");
    }
}

#[test]
fn declared_numeric_step_observes_the_bound_value_coercion() {
    let source = r#"
        const marks = { stepped: 1, missed: 1 };
        const target: any = {
            get count() { return { valueOf() { marks.stepped; return 3n; } }; },
            get decoy() { marks.missed; return 4; },
        };
        console.error(target);
    "#;
    let effects = perry_runtime_manifest::realm_source::effects::parse_text(
        r#"{
        get_once(field(arg(0), count)); increment(local(0));
        stores(local(1) -> field(arg(0), after)); returns(prim(undefined))
    }"#,
    )
    .unwrap();
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        &effects,
    );
    let host = crate::host::load(&[("step.json", &manifest)], "macos").unwrap();
    let facts = facts_with(
        source,
        FactsConfig {
            host: Some(host),
            ..Default::default()
        },
    );
    let reached = ["stepped", "missed"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key && !site.receivers.is_empty() && site.verdict != Verdict::Dead
        })
    });
    assert_eq!(reached, [true, false]);
}

#[test]
fn declared_choice_reads_the_selected_live_destination() {
    let source = r#"
        const marks = { chosenWrite: 1, otherWrite: 2, chosenRead: 3, otherRead: 4 };
        const destinations = {
            get left() { marks.chosenRead; return { set event(x) { marks.chosenWrite; } }; },
            get right() { marks.otherRead; return { set event(x) { marks.otherWrite; } }; },
        };
        console.error({ kind: undefined }, destinations);
    "#;
    let effects = perry_runtime_manifest::realm_source::effects::parse_text(
        r#"{
        get_once(field(arg(0), kind));
        choose({
            when(local(0), undefined, { yield(field(arg(1), left)); });
            when(local(0), defined, { yield(field(arg(1), right)); });
        });
        stores(integer(0) -> field(local(1), event)); returns(prim(undefined))
    }"#,
    )
    .unwrap();
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        &effects,
    );
    let host = crate::host::load(&[("choice.json", &manifest)], "macos").unwrap();
    let facts = facts_with(
        source,
        FactsConfig {
            host: Some(host),
            ..Default::default()
        },
    );
    let reached = ["chosenWrite", "otherWrite", "chosenRead", "otherRead"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key && !site.receivers.is_empty() && site.verdict != Verdict::Dead
        })
    });
    assert_eq!(reached, [true, false, true, false]);
}

#[test]
fn declared_reference_test_observes_only_a_possible_match() {
    check_declared_reference_test(
        r#"
        const marks = { matched: 1, missed: 2 };
        function listener() {}
        function different() {}
        const input = {
            listener, different,
            set yes(x) { marks.matched; },
            set no(x) { marks.missed; },
        };
        const result = console.error(input, listener) as any;
        result.comparisonMark;
    "#,
        false,
    );
}

#[test]
fn declared_reference_test_joins_both_outcomes_for_one_closure_site() {
    check_declared_reference_test(
        r#"
        const marks = { matched: 1, missed: 2 };
        const callbacks = [];
        for (let i = 0; i !== 2; i++) {
            callbacks.push(function fromOneSite() { return i; });
        }
        const listener = callbacks[0];
        const different = callbacks[1];
        if (typeof listener === "function" && typeof different === "function") {
            listener.firstClosure;
            different.secondClosure;
            const input = {
                listener, different,
                set yes(x) { marks.matched; },
                set no(x) { marks.missed; },
            };
            const result = console.error(input, listener) as any;
            result.comparisonMark;
        }
    "#,
        true,
    );
}

fn check_declared_reference_test(source: &str, same_site: bool) {
    let effects = perry_runtime_manifest::realm_source::effects::parse_text(
        r#"{
        get_once(field(arg(0), different));
        bind(arg(1));
        choose({
            when(local(0), callable, {
                when(local(1), callable, {
                    same_object(local(0), local(1));
                    when(local(2), true, { stores(local(1) -> field(arg(0), yes)); });
                    when(local(2), false, { stores(local(1) -> field(arg(0), no)); });
                    yield(local(2));
                });
            });
        });
        returns(local(2))
    }"#,
    )
    .unwrap();
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        &effects,
    );
    let host = crate::host::load(&[("match.json", &manifest)], "macos").unwrap();
    let facts = facts_with(
        source,
        FactsConfig {
            host: Some(host),
            ..Default::default()
        },
    );
    if same_site {
        let first = site(&facts, "firstClosure");
        let second = site(&facts, "secondClosure");
        assert!(!first.top && !second.top, "{first:?} {second:?}");
        // An indexed load can include undefined. The two callable arms
        // remove that alternative before comparing the two site tokens.
        assert_eq!(
            (first.receiver_prims | second.receiver_prims) & !crate::model::prim::UNDEF,
            0
        );
        assert_eq!(first.receiver_values.len(), 1, "{first:?}");
        assert_eq!(first.receiver_values, second.receiver_values);
    }
    let reached = ["matched", "missed"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key && !site.receivers.is_empty() && site.verdict != Verdict::Dead
        })
    });
    assert_eq!(reached, [same_site, true]);
    let comparison = site(&facts, "comparisonMark");
    assert!(!comparison.top, "{comparison:?}");
    assert!(comparison.receiver_values.is_empty(), "{comparison:?}");
    assert_eq!(
        comparison.receiver_prims,
        if same_site {
            crate::model::prim::BOOL
        } else {
            crate::model::prim::FALSE
        }
    );
}

#[test]
fn declared_relational_guard_selects_the_length_getter() {
    let effects = perry_runtime_manifest::realm_source::effects::parse_text(
        r#"{
        bind(integer(0));
        greater_than(arg(0), local(0));
        when(local(1), true, { get_once(field(arg(1), length)); });
        returns(prim(undefined))
    }"#,
    )
    .unwrap();
    let manifest = T_DOM.replace(
        r#"[{"util_format":{"rest":0}},{"returns":{"prim":["undefined"]}}]"#,
        &effects,
    );
    for (limit, expected) in [
        ("undefined", [false, false]),
        ("0", [false, false]),
        ("1", [false, true]),
        (
            "{ valueOf() { marks.coercionRan; return 2; } }",
            [true, true],
        ),
    ] {
        let host = crate::host::load(&[("relational.json", &manifest)], "macos").unwrap();
        let source = format!(
            r#"
            const marks = {{ coercionRan: 0, lengthRead: 0 }};
            console.error({limit}, {{ get length() {{ marks.lengthRead; return 1; }} }});
        "#
        );
        let facts = facts_with(
            &source,
            FactsConfig {
                host: Some(host),
                ..Default::default()
            },
        );
        let reached = ["coercionRan", "lengthRead"].map(|key| {
            facts.sites.iter().any(|site| {
                site.key == key && !site.receivers.is_empty() && site.verdict != Verdict::Dead
            })
        });
        assert_eq!(reached, expected, "{limit}");
    }
}

#[test]
fn registration_checks_the_selected_lists_length_only_for_a_positive_limit() {
    for (limit, expected) in [(0, false), (2, true)] {
        let src = format!(
            r#"
            import {{ EventEmitter }} from "node:events";
            const marks = {{ didPush: 0, didReadLength: 0, didReadWarned: 0 }};
            const list = {{
                push(cb: any) {{ marks.didPush; }},
                get length() {{ marks.didReadLength; return 1; }},
                get warned() {{ marks.didReadWarned; return false; }}
            }};
            const receiver = {{ _events: {{ socket: list }}, _maxListeners: {limit} }};
            EventEmitter.prototype.on.call(receiver, "socket", () => {{}});
        "#
        );
        let facts = facts(&src);
        let reached = ["didPush", "didReadLength", "didReadWarned"].map(|key| {
            facts.sites.iter().any(|site| {
                site.key == key && !site.receivers.is_empty() && site.verdict != Verdict::Dead
            })
        });
        assert_eq!(reached, [true, expected, false], "limit {limit}");
    }
}

/// Rule EE-DECLARED: the declared `_addListener` is the registration's only
/// model on a program receiver. Node reads `warned` only when the list
/// outgrew the limit (`existing.length > m`); here `length` 1 is not above
/// 2, so `warned` stays unread. EE-ADD, run beside the declared effect,
/// would read it (its leak check has no `length > m` test).
#[test]
fn the_declared_registration_is_the_only_model_of_the_call() {
    let src = r#"
        import { EventEmitter } from "node:events";
        const marks = { didPush: 0, didReadLength: 0, didReadWarned: 0 };
        const list = {
            push(cb: any) { marks.didPush; },
            get length() { marks.didReadLength; return 1; },
            get warned() { marks.didReadWarned; return false; }
        };
        const receiver = { _events: { socket: list }, _maxListeners: 2 };
        EventEmitter.prototype.on.call(receiver, "socket", () => {});
    "#;
    let facts = facts(src);
    let reached = ["didPush", "didReadLength", "didReadWarned"].map(|key| {
        facts.sites.iter().any(|site| {
            site.key == key && !site.receivers.is_empty() && site.verdict != Verdict::Dead
        })
    });
    assert_eq!(reached, [true, true, false]);
}

#[test]
fn active_registration_clones_the_list_before_the_event_map_setter() {
    for active in [0, 1] {
        let source = format!(
            r#"
            import {{ EventEmitter }} from "node:events";
            const marks = {{ firstIndex: 0, originalPush: 0, copiedStore: 0, readWarned: 0, unrelatedEvent: 0 }};
            const listener = () => {{}};
            const list = new Proxy({{
                get 0() {{ marks.firstIndex; return listener; }},
                1: listener,
                length: 2,
                push(cb: any) {{ marks.originalPush; }},
                get warned() {{ marks.readWarned; return false; }}
            }}, {{
                get(target, key, receiver) {{
                    if (typeof key === "symbol") return {active};
                    return Reflect.get(target, key, receiver);
                }}
            }});
            const map = {{
                get otherEvent() {{ marks.unrelatedEvent; }},
                get socket() {{ return list; }},
                set socket(value) {{ marks.copiedStore; }}
            }};
            EventEmitter.prototype.on.call({{ _events: map, _maxListeners: 0 }}, "socket", listener);
        "#
        );
        let facts = facts(&source);
        let reached = |key: &str| {
            facts.sites.iter().any(|site| {
                site.key == key && !site.receivers.is_empty() && site.verdict != Verdict::Dead
            })
        };
        // Node pushes the original list when inactive and observes the clone
        // operations when active. Registration may conservatively join both paths.
        if active == 0 {
            assert!(reached("originalPush"));
        } else {
            for key in ["firstIndex", "copiedStore", "readWarned"] {
                assert!(reached(key), "missing {key} on the active path");
            }
        }
        for site in &facts.sites {
            assert!(!site.top, "emitting {active}, {site:?}");
        }
        assert!(
            !reached("unrelatedEvent"),
            "registration read a different event"
        );
    }
}
