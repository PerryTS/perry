//! Rule PROXYNEW: `new` of the builtin Proxy constructor as a value (a load
//! of the global, an alias, the native-host lowering's `NewDynamic` of the
//! global read) is ProxyCreate(target, handler) (ECMA-262 28.2.1.1, 10.5.14):
//! the Proxy object whose internal methods run the handler's traps, as
//! `new Proxy(t, h)` by name. Its arguments reach no other code.
use super::*;

const PRE: &str = r#"
declare function external(x: unknown): void;
class Payload { n = 1; }
const payload = new Payload();
"#;

/// `px` = `new <ctor>(t, h)`, then `op`; the site `payload.n` is proven
/// unless `payload` reached unknown code.
fn site(ctor: &str, callee: &str, t: &str, h: &str, op: &str, proven: bool) -> Result<(), String> {
    let src = format!(
        "{PRE}{ctor}\nconst px: any = new {callee}({t}, {{ {h} }});\n{op}\nconsole.log(payload.n); // LOOKUP_N\n"
    );
    let at = src.find("// LOOKUP_N").expect("named site");
    let line = src[..at].rfind('\n').map_or(0, |p| p + 1) as u32;
    let pf = facts(&src);
    let d = pf.dump_text();
    let sites: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == "n" && (line..at as u32).contains(&s.byte_offset))
        .collect();
    if sites.is_empty() {
        return Err(format!("missing LOOKUP_N\n{d}"));
    }
    if (sites.iter()).any(|s| !matches!(s.verdict, Verdict::No(_)) != proven) {
        return Err(format!(
            "LOOKUP_N expected proven={proven}: {:?}\n{src}\n{d}",
            sites.iter().map(|s| &s.verdict).collect::<Vec<_>>()
        ));
    }
    Ok(())
}

const GET_OUT: &str = "get(t: any, k: any) { external(payload); return 1; }";
const GET_KEEP: &str = "get(t: any, k: any) { return t[k]; }";

fn cases(ctor: &str, callee: &str) -> Vec<String> {
    let runs = [
        // The handler's `get` trap runs on a read of the Proxy, not before.
        ("{}", GET_OUT, "px.x;", false),
        ("{}", GET_OUT, "", true),
        ("{}", GET_KEEP, "px.x;", true),
        // The target is the Proxy's target only: it reaches no other code.
        ("payload", "", "", true),
        ("payload", GET_KEEP, "px.n;", true),
        // VS Code's delayed-service shape: a null-prototype target.
        ("Object.create(null)", GET_KEEP, "px.onDidChange;", true),
    ];
    (runs.iter())
        .filter_map(|&(t, h, op, p)| {
            site(ctor, callee, t, h, op, p)
                .err()
                .map(|e| format!("[{ctor} | {t} | {h} | {op}] {e}"))
        })
        .collect()
}

/// Red before PROXYNEW: the value's construct was the unknown constructor:
/// target and handler escaped and the result was unknown.
#[test]
fn new_of_the_proxy_constructor_value_is_proxy_create() {
    let mut open = cases("const P: any = Proxy;", "P");
    open.extend(cases(
        "const P: any = Math.random() > 0.5 ? Proxy : undefined;",
        "P",
    ));
    open.extend(cases("const P: any = globalThis.Proxy;", "P"));
    let short: Vec<_> = open
        .iter()
        .map(|e| e.lines().take(2).collect::<Vec<_>>().join(" "))
        .collect();
    assert!(open.is_empty(), "{short:#?}");
}

/// Control: `new` of an unknown constructor value still hands its arguments
/// to unknown code.
#[test]
fn new_of_an_unknown_constructor_value_escapes_its_arguments() {
    let ctor = "const P: any = new Function(process.argv[2]);";
    site(ctor, "P", "payload", "", "", false).unwrap();
}

/// The native-host lowering makes `new Proxy(t, h)` by name a `new` of the
/// global's value (perry-hir lower/native_host.rs `lower_new`): Feather
/// PerryCode round 44, VS Code InstantiationService._createServiceInstance
/// (workbench.js:430865), `return new Proxy(Object.create(null), { get })`.
#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_new_proxy_by_name_is_proxy_create() {
    let open = cases("", "Proxy");
    let short: Vec<_> = open
        .iter()
        .map(|e| e.lines().take(2).collect::<Vec<_>>().join(" "))
        .collect();
    assert!(open.is_empty(), "{short:#?}");
}
