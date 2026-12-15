//! Typed-array element sites (`ta_elements`, R-TA-SITE): the owner kind of
//! every receiver value at an element site.
//!
//! The negative control: `PERRY_FACTS_SABOTAGE=taelement` (read by `solve`
//! when set) publishes every refused site, so `refused_*` go red.

use crate::FactsConfig;

fn solve(sabotage: Option<&str>) -> crate::ProgramFacts {
    let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let env = std::env::var("PERRY_FACTS_SABOTAGE").ok();
    let cfg = FactsConfig {
        diagnostics: true,
        max_work: Some(50_000_000),
        sabotage: sabotage.map(str::to_string).or(env),
        ..FactsConfig::default()
    };
    crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// SWC offsets are 1-based.
fn at(text: &str) -> u32 {
    assert_eq!(SRC.matches(text).count(), 1, "`{text}` names one site");
    SRC.find(text).expect("site in source") as u32 + 1
}

/// The published kind of the element site at `text`.
fn kind(pf: &crate::ProgramFacts, text: &str) -> Option<u8> {
    let offset = at(text);
    pf.bindings_for("t.ts")
        .expect("module bindings")
        .ta_elements
        .iter()
        .find(|(o, _)| *o == offset)
        .map(|(_, k)| *k)
}

/// The dump line of the element site at `text`.
fn line(pf: &crate::ProgramFacts, text: &str) -> String {
    let head = format!("# ta_element module=0 offset={} ", at(text));
    pf.rep_probe
        .iter()
        .find(|l| l.starts_with(&head))
        .unwrap_or_else(|| panic!("no `{head}` line"))[head.len()..]
        .to_string()
}

const SRC: &str = r#"
const N = Number(process.argv[2] || "8");
// accepted
const ca = new Float64Array(8);
ca[1] = 2;
function unionLet(n: number): number {
  let ub: Int32Array | null = null;
  let s = 0;
  if (n > 0) {
    ub = new Int32Array(n);
    for (let j = 0; j < n; j++) ub[j] = j;
    s = ub[3];
  }
  return s;
}
let mv: Uint32Array = new Uint32Array(4);
function rebuild(n: number): number {
  mv = new Uint32Array(n);
  mv[2] = 7;
  return mv.length;
}
class Holder {
  fa: Uint8Array;
  constructor(a: Uint8Array) { this.fa = a; }
}
const holder = new Holder(new Uint8Array(4));
holder.fa[3] = 9;
function param(pa: Uint8ClampedArray): number { pa[0] = 300; return pa[0]; }
// refused
function mixed(mx: Float64Array | Int32Array): number { return mx[0]; }
const sbase = new Float64Array(8);
const sv = sbase.subarray(2);
sv[0] = 1;
const vb = new Int32Array(new ArrayBuffer(16));
vb[0] = 1;
// A `Uint8Array`-typed local store lowers to `Uint8ArraySet` (no element
// site); the nullable annotation keeps these on the element path.
const rb: Uint8Array | null = new Uint8Array(new ArrayBuffer(4, { maxByteLength: 8 }));
rb![0] = 1;
const shb: Uint8Array | null = new Uint8Array(new SharedArrayBuffer(4));
shb![0] = 1;
const wmem = new WebAssembly.Memory({ initial: 1 });
const wv: Uint8Array | null = new Uint8Array(wmem.buffer);
wv![0] = 1;
const mz: Float64Array | null = N > 100 ? new Float64Array(2) : null;
function nullable(): number { return mz![0]; }
// R-TA-SITE-DECL: a `Uint8Array`-declared binding lowers to `Uint8ArrayGet` /
// `Uint8ArraySet`, which carry their element site too.
function declRead(dp: Uint8Array): number { dp[1] = 7; return dp[2]; }
const dvo = new Uint8Array(8);
function declView(dv: Uint8Array): number { dv[0] = 1; return dv[1]; }
const tp: any = (globalThis as any)["x" + N];
tp[0] = 2;
const bi = new BigInt64Array(2);
bi[0] = 1n;
console.log(unionLet(N), rebuild(N), param(new Uint8ClampedArray(2)),
  mixed(new Float64Array(2)), mixed(new Int32Array(2)), nullable(),
  declRead(new Uint8Array(4)), declView(dvo.subarray(2)));
"#;

#[test]
fn accepted_sites_carry_the_owner_kind() {
    let pf = solve(None);
    for (text, k) in [
        ("ca[1]", 7),
        ("ub[j]", 4),
        ("ub[3]", 4),
        ("mv[2]", 5),
        ("holder.fa[3]", 1),
        ("pa[0] = 300", 8),
        ("pa[0];", 8),
        ("dp[1] = 7", 1),
        ("dp[2]", 1),
    ] {
        assert_eq!(kind(&pf, text), Some(k), "{text}: {}", line(&pf, text));
    }
    // R-TA-VIEW: `sbase.subarray(2)` and `dvo.subarray(2)` are views of
    // closed owners (no buffer read, no transfer): their sites are proven
    // as views, the declared `Uint8Array` binding's too.
    for (text, l) in [
        ("sv[0]", "kind=7 view"),
        ("dv[0] = 1", "kind=1 view"),
        ("dv[1]", "kind=1 view"),
    ] {
        assert_eq!(line(&pf, text), l, "{text}");
    }
}

#[test]
fn refused_sites_name_why() {
    let pf = solve(None);
    for (text, why) in [
        ("mx[0]", "refused=receiver:mixed-kinds"),
        ("vb[0]", "refused=receiver:not-owner"),
        ("rb![0]", "refused=receiver:not-owner"),
        ("shb![0]", "refused=receiver:not-owner"),
        ("wv![0]", "refused=receiver:not-owner"),
        ("mz![0]", "refused=receiver:primitive"),
        ("tp[0]", "refused=receiver:"),
        ("bi[0]", "refused=receiver:bigint"),
    ] {
        assert_eq!(kind(&pf, text), None, "{text}: {}", line(&pf, text));
        assert!(
            line(&pf, text).starts_with(why),
            "{text}: {}",
            line(&pf, text)
        );
    }
}

#[test]
fn sabotage_publishes_refused_sites() {
    let pf = solve(Some("taelement"));
    for text in ["mx[0]", "vb[0]", "mz![0]", "wv![0]", "dv[1]"] {
        assert!(kind(&pf, text).is_some(), "{text}: {}", line(&pf, text));
    }
}
