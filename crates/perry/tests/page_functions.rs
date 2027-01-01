//! Page functions of a tree of pages in one typed array, compiled as the
//! driver compiles them: the entry costs between one page's load and the
//! next. Each is checked against its off switch.
//!
//! The behavioural half (against node) is
//! `tests/parity/language/typed-array/region-page-loops.ts`.

use std::path::PathBuf;
use std::process::Command;

const SOURCE: &str = r#"
function shift(pages: Uint32Array, g: number, pos: number, k: number): void {
  const cnt = pages[g + 1];
  for (let j = cnt; j > pos; j--) {
    pages[g + 4 + 2 * j] = pages[g + 4 + 2 * (j - 1)];
    pages[g + 5 + 2 * j] = pages[g + 5 + 2 * (j - 1)];
  }
  pages[g + 4 + 2 * pos] = k;
}
function lower(pages: Uint32Array, g: number, k: number): number {
  let lo = 0, hi = pages[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
function walk(pages: Uint32Array, k: number): number {
  let p = pages[0];
  for (;;) {
    const g = p * 4096;
    if (pages[g] === 1) return p;
    p = pages[g + 5 + 2 * lower(pages, g, k)];
  }
}
function add(pages: Uint32Array, st: Uint32Array, k: number): void {
  const g = st[1] * 4096;
  shift(pages, g, lower(pages, g, k), k);
  pages[g + 1]++;
}
function run(n: number): number {
  const pages = new Uint32Array(1 << 16), st = new Uint32Array(2);
  for (let i = 0; i < n; i++) add(pages, st, i);
  pages[0] = 1;
  return walk(pages, 3) + lower(pages, 0, 3);
}
console.log(run(50));
"#;

/// The IR of the typed entry of `name`, compiled with `switch` (if any) off.
/// The page functions of [`SOURCE`] would go into their callers, and its arrays
/// keep their birth length; the entry costs are those of a function that stands
/// alone and of an array whose length can change.
fn function(name: &str, switch: Option<&str>) -> String {
    let mut env = vec![
        ("PERRY_INLINE_LOOP_HELPER", "0"),
        ("PERRY_TA_LEN_CONST", "0"),
    ];
    env.extend(switch.map(|s| (s, "0")));
    function_of(SOURCE, name, &env)
}

/// The typed entry of `name` in any program, with `env` set.
fn function_of(source: &str, name: &str, env: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("pages.ts");
    std::fs::write(&entry, source).expect("write entry");
    let ll = dir.path().join("ll");
    std::fs::create_dir_all(&ll).expect("ll dir");
    let mut cmd = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_perry")));
    cmd.current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(dir.path().join("pages"))
        .arg("--no-cache")
        .arg("--no-link")
        .env("PERRY_SAVE_LL", &ll);
    cmd.envs(env.iter().copied());
    let out = cmd.output().expect("run perry compile");
    assert!(
        out.status.success(),
        "compile failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ir: String = std::fs::read_dir(&ll)
        .expect("ll dir")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "ll"))
        .map(|p| std::fs::read_to_string(p).expect("read ll"))
        .collect();
    // The specialized entry, else the one of the function's typed signature,
    // else the only one.
    let entry = |suffix: &str| {
        let needle = format!("@perry_fn_pages_ts__{name}{suffix}");
        ir.split("\ndefine ")
            .find(|d| d.lines().next().is_some_and(|l| l.contains(&needle)))
    };
    let body = entry("$spec_ta")
        .or_else(|| entry("$sig"))
        .or_else(|| entry("$spec_b_b"))
        .or_else(|| entry("("))
        .unwrap_or_else(|| panic!("no typed entry of {name}"));
    body[..body.find("\n}\n").expect("a body ends")].to_owned()
}

/// The lines of the blocks whose label is `prefix.<number>`.
fn blocks(f: &str, prefix: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in f.lines() {
        if let Some(label) = l.strip_suffix(':').filter(|l| !l.contains(' ')) {
            inside = label
                .strip_prefix(prefix)
                .and_then(|r| r.strip_prefix('.'))
                .is_some_and(|n| n.bytes().all(|c| c.is_ascii_digit()));
        }
        if inside {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// The count read by a page function's `let` is the extent of its loop
/// without a trip through a double: the word is used where it is the value
/// the binding holds, and any other value is converted. With the webs beside
/// a pair, the search's own locals are integers and need no such word.
#[test]
fn an_extent_read_from_an_element_keeps_its_word() {
    let on = function("lower", Some("PERRY_FACTS_PAIR_PARTNERS"));
    assert!(
        blocks(&on, "int.twin.done").contains("phi i32")
            && blocks(&on, "int.twin.convert").contains("fptosi"),
        "{on}"
    );
    let off = function_of(
        SOURCE,
        "lower",
        &[
            ("PERRY_TA_LEN_CONST", "0"),
            ("PERRY_INLINE_LOOP_HELPER", "0"),
            ("PERRY_FACTS_PAIR_PARTNERS", "0"),
            ("PERRY_INT_TWIN", "0"),
        ],
    );
    assert!(!off.contains("int.twin"), "{off}");
}

/// A held receiver is computed for the ordinary loop only, behind the
/// call-free copy, which admits its receivers itself.
#[test]
fn a_region_does_not_pay_for_the_hold_of_its_miss_path() {
    let hold = "; ta.hold.region ";
    let on = function("lower", None);
    assert_eq!(on.matches(hold).count(), 1, "{on}");
    assert!(blocks(&on, "indexed.owner.slow").contains(hold), "{on}");
    let off = function("lower", Some("PERRY_TA_HOLD_SINK"));
    assert_eq!(off.matches(hold).count(), 1, "{off}");
    assert!(!blocks(&off, "indexed.owner.slow").contains(hold), "{off}");
}

/// An element that may be `undefined` turns into NaN on a predicted branch,
/// not in a select between one page's load and the next.
#[test]
fn an_undefined_operand_leaves_by_a_branch() {
    let on = function("walk", None);
    assert!(
        blocks(&on, "facts_num.undef").contains("asm sideeffect \"\", \"\"()"),
        "{on}"
    );
    let off = function("walk", Some("PERRY_NAN_BRANCH"));
    assert!(!off.contains("facts_num.undef"), "{off}");
}

/// A local with an integer pair (R-INT-OR-MISS) that a region assigns: the
/// region's exit writes the pair beside the double, or a later `hi + 1` uses
/// the value from before the loop.
#[test]
fn a_region_writes_the_integer_pair_of_a_local() {
    let source = r#"
function last(a: Uint16Array, b: Uint8Array, n: number): string {
  let hi = a[0];
  for (let q = 0; q < n; q++) hi = b[q + 1];
  return (hi + 1) + "," + (hi < 5) + "," + b[hi + 1];
}
console.log(last(new Uint16Array([500, 3]), new Uint8Array(8), 3));
"#;
    let exit = "indexed.owner.exit";
    let on = function_of(source, "last", &[]);
    assert!(blocks(&on, exit).contains("store i1"), "{on}");
    let stale = function_of(source, "last", &[("PERRY_FACTS_SABOTAGE", "iomstale")]);
    assert!(blocks(&stale, exit).contains("store double"), "{stale}");
    assert!(!blocks(&stale, exit).contains("store i1"), "{stale}");
}

/// A bulk `arr[j] += 1` that stops at a non-number resumes in the ordinary
/// loop: the counter's integer pair is at that index too, or the elements
/// before it are raised twice. In check mode each read of a pair compares it
/// with the binding's own slot.
#[test]
fn a_resumed_loop_starts_at_the_integer_pair_of_its_counter() {
    let source = r#"
function raise(arr: any[], start: Uint8Array, at: number): string {
  for (let j = start[at]; j < 11; j++) arr[j] = arr[j] + 1;
  return arr.join();
}
const arr: any[] = [0, 1, 2, "s", 4, 5, 6, 7, 8, 9, 10, 11];
console.log(raise(arr, new Uint8Array([1, 2]), Number(process.argv[2] ?? 0)));
"#;
    let resume = "numeric.range_add.fallback";
    let on = function_of(source, "raise", &[]);
    assert!(blocks(&on, resume).contains("store i1"), "{on}");
    assert!(!on.contains("u32.local.verify_miss"), "{on}");
    let stale = function_of(source, "raise", &[("PERRY_FACTS_SABOTAGE", "iomstale")]);
    assert!(blocks(&stale, resume).contains("store double"), "{stale}");
    assert!(!blocks(&stale, resume).contains("store i1"), "{stale}");
    let check = function_of(source, "raise", &[("PERRY_VERIFY_FACTS", "1")]);
    assert!(check.contains("u32.local.verify_miss"), "{check}");
}

/// The entry of a region over a proven owner reads the length and the data
/// pointer from the address an element access reads them from, so the access
/// in front of the loop has loaded both already.
#[test]
fn a_region_entry_reads_the_header_as_an_access_does() {
    let external = "indexed.owner.data.external";
    let on = function("lower", None);
    assert!(on.contains("indexed.owner.attached"), "{on}");
    assert!(!on.contains(external), "{on}");
    let off = function("lower", Some("PERRY_REGION_HEADER"));
    assert!(blocks(&off, external).contains("load ptr"), "{off}");
}

/// A helper that loops over a typed array is part of its caller
/// (R-INLINE-LOOP), also as an operand behind number arithmetic.
// A compiler on Windows cannot name the frame of a copied helper (LLVM-C.dll has
// no way to write the inline chains), so each helper stays a function there.
#[cfg(not(windows))]
#[test]
fn a_loop_helper_is_part_of_its_caller() {
    let helper = "@perry_fn_pages_ts__lower";
    let on = function_of(SOURCE, "walk", &[]);
    assert!(!on.contains(helper), "{on}");
    let off = function("walk", None);
    assert!(off.contains(helper), "{off}");
    // `add` is part of `run` itself, and the copy is in the loop there.
    let shift = "call double @perry_fn_pages_ts__shift";
    let on = function_of(SOURCE, "run", &[]);
    assert!(!on.contains(shift), "{on}");
    let off = function("run", None);
    assert!(off.contains(shift), "{off}");
    // A Uint8Array's elements have expressions of their own.
    let bytes = r#"
const WORDS = 8;
function lookup(a: Uint8Array, p: number, n: number): number {
  for (let i = 0; i < 3; i++) { const g = p * WORDS; p = a[g + 1 + 2 * sum(a, n)]; }
  return p;
}
function sum(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function fill(a: Uint8Array, n: number): void { for (let i = 0; i < n; i++) a[i] = i; }
function rounds(a: Uint8Array, n: number): number {
  let r = 0;
  for (let j = 0; j < n; j++) { fill(a, j); r = r + sum(a, n); }
  return r;
}
const u = new Uint8Array(64);
console.log(rounds(u, Number(process.argv[2] ?? 9)), lookup(u, 1, Number(process.argv[2] ?? 9)));
"#;
    let calls =
        |ir: &str| ["sum", "fill"].map(|f| ir.contains(&format!("@perry_fn_pages_ts__{f}")));
    let on = function_of(bytes, "rounds", &[]);
    assert_eq!(calls(&on), [false; 2], "{on}");
    let off = function_of(bytes, "rounds", &[("PERRY_INLINE_LOOP_HELPER", "0")]);
    assert_eq!(calls(&off), [true; 2], "{off}");
    // `g + 1` in front of the call is Number arithmetic: `g` is a product
    // with a constant.
    let on = function_of(bytes, "lookup", &[]);
    assert!(!on.contains("@perry_fn_pages_ts__sum"), "{on}");
    // Nothing calls the helpers any more: their code is not compiled.
    // Were one entered all the same, it stops the program.
    let gone = function_of(bytes, "sum", &[]);
    assert!(
        gone.contains("@llvm.trap()") && !gone.contains(" phi "),
        "{gone}"
    );
    let kept = function_of(bytes, "sum", &[("PERRY_INLINE_LOOP_HELPER", "0")]);
    assert!(kept.contains(" phi ") || kept.contains("fcmp"), "{kept}");
}

/// An operand that can do something, or that the helper could change, runs
/// before the helper; a helper that calls, or leaves from inside its loop,
/// keeps its own frame.
#[cfg(not(windows))] // See `a_loop_helper_is_part_of_its_caller`.
#[test]
fn a_loop_helper_stays_where_order_or_exits_need_it() {
    let source = r#"
let seen = 0;
function sum(a: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s + a[i];
  return s;
}
function first(a: Uint8Array, k: number): number {
  for (let i = 0; i < 9; i++) if (a[i] === k) return i;
  return -1;
}
function note(): number { seen++; if (seen > 3) console.log(seen); return seen; }
function ordered(a: Uint8Array): number { let r = 0; for (let i = 0; i < 2; i++) r = note() + sum(a, 4); return r; }
function early(a: Uint8Array, k: number): number { let r = 0; for (let i = 0; i < 2; i++) r = r + first(a, k + i); return r; }
const a = new Uint8Array(9);
console.log(ordered(a), early(a, 1));
"#;
    let ordered = function_of(source, "ordered", &[]);
    assert!(ordered.contains("@perry_fn_pages_ts__sum"), "{ordered}");
    // The copy tried there was dropped, the one in `plain` stayed: the call
    // that is left needs the helper's own code.
    let both = source.replace(
        "function early",
        "function plain(a: Uint8Array): number { let r = 0; for (let i = 0; i < 2; i++) r = r + sum(a, i); return r; }\nfunction early",
    );
    let both = both.replace("console.log(ordered(a)", "console.log(plain(a), ordered(a)");
    let plain = function_of(&both, "plain", &[]);
    assert!(!plain.contains("@perry_fn_pages_ts__sum"), "{plain}");
    let sum = function_of(&both, "sum", &[]);
    assert!(!sum.contains("@llvm.trap()"), "{sum}");
    let early = function_of(source, "early", &[]);
    assert!(early.contains("@perry_fn_pages_ts__first"), "{early}");
}

/// From one page to the next every value stays an integer: the page number a
/// parameter brings, the offset, the search and the child it finds
/// (R-IOM-FACTS and the webs beside a pair).
#[test]
fn a_page_walk_stays_in_integers() {
    let source = r#"
function find(pages: Uint32Array, root: number, k: number): number {
  let p = root;
  for (;;) {
    const g = p * 4096;
    if (pages[g] === 1) return p;
    let lo = 1, hi = pages[g + 1];
    while (lo < hi) {
      const m = (lo + hi) >>> 1;
      if (pages[g + 4 + 2 * m] <= k) lo = m + 1;
      else hi = m;
    }
    p = pages[g + 5 + 2 * (lo - 1)];
  }
}
const pages = new Uint32Array(1 << 16), st = new Uint32Array(2);
pages[4096] = 1; pages[1] = 3; pages[5] = 1; pages[7] = 1; pages[9] = 1;
let s = 0;
for (let i = 0; i < Number(process.argv[2] ?? 9); i++) s += find(pages, st[1], i);
console.log(s);
"#;
    let doubles = |ir: &str| ir.contains("fmul double") || ir.contains("fadd double");
    let on = function_of(source, "find", &[]);
    assert!(!doubles(&on), "{on}");
    for switch in ["PERRY_IOM_FACTS", "PERRY_FACTS_PAIR_PARTNERS"] {
        let off = function_of(source, "find", &[(switch, "0")]);
        assert!(doubles(&off), "{switch}: {off}");
    }
}

/// A local that holds an element enters a loop region as the integer it is:
/// neither its start, its bound nor its offset goes through a double
/// (R-REGION-PAIR).
#[test]
fn a_region_takes_an_element_as_its_integer() {
    let source = r#"
function shift(pages: Uint32Array, st: Uint32Array, k: number): number {
  const g = st[1] * 4096;
  let lo = 0, hi = pages[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] < k) lo = m + 1;
    else hi = m;
  }
  const cnt = pages[g + 1], pos = st[0];
  for (let j = cnt; j > pos; j--) pages[g + 4 + 2 * j] = pages[g + 2 + 2 * j];
  return hi;
}
const pages = new Uint32Array(1 << 16), st = new Uint32Array(2);
let s = 0;
for (let i = 0; i < Number(process.argv[2] ?? 9); i++) s += shift(pages, st, i);
console.log(s);
"#;
    // The blocks between a loop's first test and its body.
    let entry = |ir: &str| blocks(ir, "indexed.owner.admitted");
    let on = entry(&function_of(source, "shift", &[]));
    assert!(on.contains("icmp"), "no region entry: {on}");
    for conversion in ["fptosi", "sitofp", "uitofp", "fcmp oeq"] {
        assert!(!on.contains(conversion), "{conversion}: {on}");
    }
    let off = entry(&function_of(source, "shift", &[("PERRY_REGION_PAIR", "0")]));
    assert!(off.contains("fptosi"), "{off}");
}

/// An argument that is an element or `undefined` crosses a direct call in an
/// integer register, and the callee's own copy of it takes that register, not
/// a double (R-INT-ARG).
#[test]
fn an_integer_argument_crosses_in_a_register() {
    let source = r#"
function find(pages: Uint32Array, root: number, k: number): number {
  let p = root;
  for (let d = 0; d < 9; d++) {
    const g = p * 4096;
    if (pages[g] === 1) return p;
    let lo = 1, hi = pages[g + 1];
    while (lo < hi) {
      const m = (lo + hi) >>> 1;
      if (pages[g + 4 + 2 * m] <= k) lo = m + 1;
      else hi = m;
    }
    p = pages[g + 5 + 2 * (lo - 1)];
  }
  return p;
}
const pages = new Uint32Array(1 << 16), st = new Uint32Array(2);
pages[4096] = 1; pages[1] = 3; pages[5] = 1; pages[7] = 1; pages[9] = 1;
let s = 0;
for (let i = 0; i < Number(process.argv[2] ?? 9); i++) s += find(pages, st[i], i);
console.log(s);
"#;
    let registers = |env: &[(&str, &str)]| {
        let ir = function_of(source, "find", env);
        let define = ir.lines().next().unwrap_or_default().to_owned();
        define.matches("i64 %arg").count()
    };
    // The array's pointer, and the page number.
    assert_eq!(registers(&[]), 2);
    assert_eq!(registers(&[("PERRY_INT_ARG", "0")]), 1);
}

/// A function that holds a typed array zeroes no cell at its entry: the one a
/// non-owner addresses is a constant (R-TA-HOLD-EMPTY).
#[test]
fn a_hold_zeroes_no_cell_at_the_entry() {
    let clears = |ir: &str| {
        ir.lines().any(|l| {
            l.contains("alloca [64 x i8]") || (l.contains("@llvm.memset") && l.contains("i64 64"))
        })
    };
    let on = function("lower", None);
    assert!(!clears(&on), "{on}");
    let off = function("lower", Some("PERRY_TA_HOLD_EMPTY"));
    assert!(clears(&off), "{off}");
}

/// An array that keeps its birth length has a constant length, no attached
/// test and a known place of its elements (R-TA-LEN-CONST).
#[test]
fn a_fixed_length_is_a_constant() {
    let source = r#"
function get(a: Uint32Array, i: number): number { return a[i] + 1; }
function run(n: number): number {
  const a = new Uint32Array(5000);
  let s = 0;
  for (let i = 0; i < n; i += 7) s += get(a, a[i] + i);
  return s;
}
console.log(run(Number(process.argv[2] ?? 90)));
"#;
    let on = function_of(source, "get", &[]);
    assert!(on.contains("i32 5000 to i64"), "{on}");
    let off = function_of(source, "get", &[("PERRY_TA_LEN_CONST", "0")]);
    assert!(!off.contains("i32 5000 to i64"), "{off}");
    let load = "tael.get.load";
    assert!(!blocks(&on, load).contains("select"), "{on}");
    let off = function_of(source, "get", &[("PERRY_TA_PLACE_CONST", "0")]);
    assert!(off.contains("i32 5000 to i64"), "{off}");
    assert!(blocks(&off, load).contains("select"), "{off}");
    // A length that can change stays a load.
    let detached = source.replace(
        "  return s;",
        "  structuredClone(a.buffer, { transfer: [a.buffer] }); return s + a.length;",
    );
    let gone = function_of(&detached, "get", &[]);
    assert!(!gone.contains("i32 5000 to i64"), "{gone}");
}

/// A byte stream detaches an array handed to it, however the call is made: such
/// an array has no fixed length.
#[test]
fn an_array_a_byte_stream_takes_has_no_fixed_length() {
    let program = |hand: &str| {
        r#"
let controller!: ReadableByteStreamController;
new ReadableStream({ type: "bytes", start(c) { controller = c; } });
function hand(a: Uint32Array, how: (a: Uint32Array) => void): void { how(a); }
function reader(): ReadableStreamBYOBReader {
  const source = new ReadableStream({ type: "bytes", start(c) { c.enqueue(new Uint8Array(6000)); } });
  return source.getReader({ mode: "byob" });
}
async function answer(a: Uint32Array, how: (request: ReadableStreamBYOBRequest, view: Uint8Array) => void): Promise<void> {
  const source = new ReadableStream({ type: "bytes", pull(c) {
    const request = (c as ReadableByteStreamController).byobRequest!;
    how(request, new Uint8Array(request.view!.buffer as ArrayBuffer, 0, 4));
  } });
  await source.getReader({ mode: "byob" }).read(a);
}
function get(a: Uint32Array, i: number): number { return a[i] + 1; }
function run(n: number): number {
  const a = new Uint32Array(5000);
  let s = 0;
  for (let i = 0; i < n; i += 7) s += get(a, a[i] + i);
  const take = async () => { HAND };
  take();
  return s;
}
console.log(run(Number(process.argv[2] ?? 90)));
"#
        .replace("HAND", hand)
    };
    // The streams alone take nothing from it, nor does a read in the closure.
    let kept = function_of(&program("console.log(a[0]);"), "get", &[]);
    assert!(kept.contains("i32 5000 to i64"), "{kept}");
    for hand in [
        r#"controller.enqueue(a);"#,
        r#"const f = controller.enqueue.bind(controller); f(a);"#,
        r#"controller.enqueue.apply(controller, [a]);"#,
        r#"Reflect.apply(controller.enqueue, controller, [a]);"#,
        r#"[a].forEach(controller.enqueue as (chunk: Uint32Array) => void, controller);"#,
        r#"const { enqueue } = controller; enqueue.call(controller, a);"#,
        r#"const list = [(x: Uint32Array) => controller.enqueue(x)]; list[0](a);"#,
        r#"hand(a, (x) => controller.enqueue(x));"#,
        r#"controller[["en", "queue"].join("") as "enqueue"](a);"#,
        r#"new Proxy(controller.enqueue.bind(controller), {})(a);"#,
        r#"controller.enqueue(...([a] as [Uint32Array]));"#,
        r#"controller.enqueue(a.subarray(1, 3));"#,
        r#"new ReadableStream({ type: "bytes", start(c) { c.enqueue(a); } });"#,
        r#"await new ReadableStream({ type: "bytes", pull(c) { c.enqueue(a); } }).getReader().read();"#,
        r#"await reader().read(a);"#,
        r#"const r = reader(); const f = r.read.bind(r); await f(a);"#,
        r#"const r = reader(); await Reflect.apply(r.read, r, [a]);"#,
        r#"await answer(a, (request, view) => request.respondWithNewView(view));"#,
    ] {
        let gone = function_of(&program(hand), "get", &[]);
        assert!(!gone.contains("i32 5000 to i64"), "{hand}\n{gone}");
    }
}

/// Check mode reads the header of a value only after it proved the value an
/// owner: a false fact exits with its site and does not read a wild address.
#[test]
fn check_mode_proves_an_owner_before_it_reads_the_header() {
    let source = r#"
function get(a: Uint32Array, i: number): number { return a[i] + 1; }
function put(a: Uint32Array, i: number): number { a[i] = i; return i + 1; }
function run(n: number): number {
  const a = new Uint32Array(5000);
  let s = 0;
  for (let i = 0; i < n; i += 7) { s += put(a, a[i] + i); s += get(a, a[i] + i); }
  return s;
}
console.log(run(Number(process.argv[2] ?? 90)));
"#;
    for name in ["get", "put"] {
        let ir = function_of(source, name, &[("PERRY_VERIFY_FACTS", "1")]);
        let fixed = ir
            .find("fixed.owner.verify_miss")
            .expect("the length check");
        let owner = ir.find("taheld.verify_miss").expect("the owner check");
        assert!(owner < fixed, "{name}: {ir}");
    }
}

/// The facts take a birth length that is an int32: up to there it is a
/// constant, from 2^31 on a load. Compiled, not run.
#[test]
fn a_fixed_length_is_a_constant_up_to_an_int32() {
    let source = |n: u32| {
        format!(
            r#"
function get(a: Uint8Array, i: number): number {{ return a[i] + 1; }}
function run(n: number): string {{
  if (n === 0) return "none";
  const a = new Uint8Array({n});
  let s = 0;
  for (let i = 0; i < n; i++) {{ s += a[i]; a[n - i] = 2; }}
  for (let i = 0; i < n; i += 7) s += get(a, a[i] + i);
  return String(s);
}}
console.log(run(Number(process.argv[2] ?? 0)));
"#
        )
    };
    for (n, constant) in [(i32::MAX as u32, true), (1 << 31, false), (u32::MAX, false)] {
        for check in ["0", "1"] {
            let get = function_of(&source(n), "get", &[("PERRY_VERIFY_FACTS", check)]);
            let has = ["2147483647", "2147483648", "4294967295", "-2147483648"]
                .iter()
                .any(|l| get.contains(&format!("i32 {l} to i64")));
            assert_eq!(has, constant, "{n}: {get}");
        }
    }
}

/// A thread gets a copy of the array, born by the runtime in another heap:
/// its length and place are what the facts say, on both sides of the cutoff.
#[test]
fn a_thread_gets_an_array_of_the_same_length_and_place() {
    let source = r#"
import { spawn } from "perry/thread";
function sum(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i <= n; i++) { a[i] += 1; s += a[i] || 0; } return s; }
async function run(): Promise<void> {
  const small = new Uint32Array(1024), big = new Uint32Array(1025);
  for (let i = 0; i < 1025; i++) { small[i] = 2; big[i] = 3; }
  const there = await spawn(() => sum(small, 1024) + "," + sum(big, 1025) + "," + small.length + "," + big.length);
  console.log(there, sum(small, 1024), sum(big, 1025));
}
await run();
"#;
    let dir = tempfile::tempdir().expect("tempdir");
    let (entry, bin) = (dir.path().join("thread.ts"), dir.path().join("thread"));
    std::fs::write(&entry, source).expect("write entry");
    for check in ["0", "1"] {
        let out = Command::new(env!("CARGO_BIN_EXE_perry"))
            .arg("compile")
            .arg(&entry)
            .args(["--no-cache", "-o"])
            .arg(&bin)
            .env("PERRY_VERIFY_FACTS", check)
            .output()
            .expect("run perry compile");
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "compile failed\n{text}");
        let ran = Command::new(&bin).output().expect("run the program");
        let text = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "check={check}: {text}");
        let line = String::from_utf8_lossy(&ran.stdout).into_owned();
        assert_eq!(line, "3072,4100,1024,1025 3072 4100\n", "check={check}");
    }
}

/// Bindings that name one array of one length for the whole body.
const RESOLVED: &str = r#"
let junk: unknown = null;
function other(i: number): void { junk = [i, junk === null]; }
function own(n: number): number {
  const a = new Uint32Array(64);
  let s = 0;
  for (let i = 0; i < n; i++) { a[i & 63] = i; other(i); }
  for (let i = 0; i < n; i++) { s = (s + a[(i * 3) & 63]) >>> 0; other(i); }
  return s;
}
function given(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { s = (s + a[i & 63]) >>> 0; other(i); }
  return s;
}
function filled(n: number): number {
  const a = new Uint32Array(64);
  let s = 0;
  a.fill(3);
  for (let i = 0; i < n; i++) { s = (s + a[i & 63]) >>> 0; other(i); }
  return s;
}
function guarded(n: number): number {
  const a = new Uint32Array(64);
  let s = 0;
  try {
    for (let i = 0; i < n; i++) { s = (s + a[i & 63]) >>> 0; other(i); }
  } catch { s = 1; }
  return s;
}
function leaks(n: number): number {
  const a = new Uint32Array(64);
  let s = 0;
  for (let i = 0; i < n; i++) { s = (s + a[i & 63]) >>> 0; other(i); }
  structuredClone(a.buffer, { transfer: [a.buffer] });
  return s;
}
const g = new Uint32Array(64);
console.log(own(9), given(g, 9), filled(9), guarded(9), leaks(9));
"#;

/// A binding whose array keeps its length and its place computes them once,
/// and every call that may collect keeps the array alive.
#[test]
fn an_array_is_resolved_once_per_binding() {
    let of = |name: &str, env: &[(&str, &str)]| function_of(RESOLVED, name, env);
    let (once, kept) = ("; ta.resolve", "asm sideeffect \"\", \"r");
    for name in ["own", "given", "filled"] {
        let on = of(name, &[]);
        assert_eq!(on.matches(once).count(), 1, "{name}: {on}");
        assert!(on.contains(kept), "{name}: {on}");
        assert!(!on.contains("; ta.hold.region "), "{name}: {on}");
        // The proof holds, also behind a `fill` of the binding.
        let back = "; ta.resolve.given_back";
        assert!(!on.contains(back), "{name}: {on}");
        let refused = of(name, &[("PERRY_TA_RESOLVE_SABOTAGE", "refuse")]);
        assert_eq!(refused.matches(back).count(), 1, "{name}: {refused}");
        let off = of(name, &[("PERRY_TA_RESOLVE", "0")]);
        assert!(!off.contains(once), "{name}: {off}");
    }
    // A handler, and an array that can lose its bytes.
    for name in ["guarded", "leaks"] {
        let f = of(name, &[]);
        assert!(!f.contains(once), "{name}: {f}");
    }
}

/// An array nothing but a resolved binding names, read behind a call that
/// collects and allocates. The uses behind the calls keep it alive without
/// the accesses' own reads of the binding. Two controls have to give another
/// result. Without both reads the frame holds at most an address inside the
/// array: that keeps a small array, which lies in one cell, but not a large
/// one, whose elements lie outside its cell. And a collection that does not
/// read the stack loses the small ones too.
#[test]
fn a_resolved_array_only_its_binding_names_stays_alive() {
    let source = r#"
let junk: unknown[] = [];
function churn(k: number): number {
  junk = [];
  for (let i = 0; i < 40; i++) { junk.push(new Uint32Array(64).fill(0xdeadbeef)); junk.push({ k, i, s: "x" + i }); }
  return junk.length;
}
function fill(b: number): number { let s = 0; for (let i = 0; i < 20000; i++) s += churn(i + b); return s; }
function last(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + a[i & 63]) >>> 0;
  return s * 1000 + a[fill(n) & 63];
}
function endless(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; ; i++) {
    s = (s + a[i & 63]) >>> 0;
    if (i === n) return s;
    fill(i);
  }
}
function run(n: number): string {
  let s = "";
  for (let k = 0; k < 2; k++) {
    s += last(new Uint32Array(64).fill(k + 1), n) + "," + last(new Uint32Array(64).fill(k + 5), n + 1) + ",";
    s += endless(new Uint32Array(64).fill(k + 3), 2) + "," + endless(new Uint32Array(64).fill(k + 7), 3) + " ";
  }
  return s;
}
console.log(run(8));

// The element's address, or the element, from before the call.
function big(k: number): number {
  junk = [];
  for (let i = 0; i < 6; i++) junk.push(new Uint32Array(5000).fill(0xdeadbeef), { k, i });
  return junk.length;
}
function wash(b: number, large: boolean): number {
  let s = 0;
  if (large) for (let i = 0; i < 3000; i++) s += big(i + b);
  else for (let i = 0; i < 20000; i++) s += churn(i + b);
  return s > 0 ? b + 1 : 0;
}
function sum(x: number, y: number): number { return x + y; }
const parts: string[] = [];
function setSmall(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { a[i] = wash(i, l); s += a[i + 9]; } parts.push("set " + s); }
function addSmall(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { a[i] += wash(i, l); s += a[i]; } parts.push("add " + s); }
function argSmall(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { s += sum(a[i], wash(i, l)); s += a[i + 1]; } parts.push("arg " + s); }
function keySmall(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { a[wash(i, l)] = a[i + 20]; s += a[i + 1] + a[i + 9]; } parts.push("key " + s); }
function setLarge(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { a[i] = wash(i, l); s += a[i + 9]; } parts.push("set " + s); }
function addLarge(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { a[i] += wash(i, l); s += a[i]; } parts.push("add " + s); }
function argLarge(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { s += sum(a[i], wash(i, l)); s += a[i + 1]; } parts.push("arg " + s); }
function keyLarge(a: Uint32Array, n: number, l: boolean): void { let s = 0; for (let i = 0; i < n; i++) { a[wash(i, l)] = a[i + 20]; s += a[i + 1] + a[i + 9]; } parts.push("key " + s); }
for (const n of [2, 3]) {
  setSmall(new Uint32Array(64).fill(5), n, false); addSmall(new Uint32Array(64).fill(5), n, false);
  argSmall(new Uint32Array(64).fill(5), n, false); keySmall(new Uint32Array(64).fill(5), n, false);
}
for (const n of [2, 3]) {
  setLarge(new Uint32Array(5000).fill(5), n, true); addLarge(new Uint32Array(5000).fill(5), n, true);
  argLarge(new Uint32Array(5000).fill(5), n, true); keyLarge(new Uint32Array(5000).fill(5), n, true);
}
console.log(parts.join("\n"));
"#;
    let dir = tempfile::tempdir().expect("tempdir");
    let (entry, bin) = (dir.path().join("alive.ts"), dir.path().join("alive"));
    std::fs::write(&entry, source).expect("write entry");
    let ran = |sabotage: Option<&str>| {
        let mut program = Command::new(&bin);
        if let Some(word) = sabotage {
            program.env("PHEAP_SABOTAGE", word);
        }
        let out = program.output().expect("run the program");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let run = |mode: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_perry"))
            .arg("compile")
            .arg(&entry)
            .args(["--no-cache", "-o"])
            .arg(&bin)
            .env("PERRY_TA_RESOLVE_SABOTAGE", mode)
            .output()
            .expect("run perry compile");
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{mode}: compile failed\n{text}");
        ran(None)
    };
    let half = "set 10\nadd 13\narg 23\nkey 20\nset 15\nadd 21\narg 36\nkey 30\n";
    let want = format!("8001,45005,9,28 16002,54006,12,32 \n{half}{half}");
    for mode in ["none", "noreceiver", "refuse"] {
        assert_eq!(run(mode), want, "{mode}");
    }
    let unread = ran(Some("nostack"));
    assert!(!unread.starts_with("8001,"), "{unread}");
    // Every one of the large arrays is gone when it is read.
    let gone = run("nouse");
    assert_eq!(gone.lines().count(), want.lines().count(), "{gone}");
    let large = want.lines().count() - half.lines().count();
    for (at, (bad, good)) in gone.lines().zip(want.lines()).enumerate().skip(large) {
        assert_ne!(bad, good, "line {at}");
    }
}

/// The entry of a counting loop proves every index of its elements in
/// `[0, length)`, so the last step to an element, a small constant, says that
/// it does not wrap (R-REGION-ADDRESS). Nothing else does: not the steps
/// before it, not a constant of more than a page, not the ordinary loop.
#[test]
fn a_region_address_does_not_wrap() {
    let marked = |ir: &str| ir.matches("getelementptr nusw").count();
    // Two reads and two writes of the loop.
    let on = function("shift", None);
    assert_eq!(marked(&on), 4, "{on}");
    assert_eq!(marked(&blocks(&on, "indexed.owner.fast")), 4, "{on}");
    let off = function("shift", Some("PERRY_REGION_ADDRESS"));
    assert_eq!(marked(&off), 0, "{off}");
    let source = r#"
function odd(a: Float64Array, g: number, n: number): void {
  for (let i = 1; i < n; i++) a[g + 2 * i - 1] = a[g + 2 * i + 600];
}
const a = new Float64Array(4096);
for (let k = 0; k < 9; k++) odd(a, k, Number(process.argv[2] ?? 50));
console.log(a[3]);
"#;
    let ir = function_of(source, "odd", &[("PERRY_INLINE_LOOP_HELPER", "0")]);
    let fast = blocks(&ir, "indexed.owner.fast");
    let steps: Vec<_> = fast
        .lines()
        .filter(|l| l.contains("getelementptr nusw"))
        .collect();
    assert_eq!(steps.len(), 1, "{ir}");
    assert!(steps[0].ends_with(", i64 -8"), "{ir}");
    assert_eq!(marked(&ir), 1, "{ir}");
    // The step before it is plain.
    let base = steps[0]
        .split(", ptr ")
        .nth(1)
        .and_then(|r| r.split(',').next());
    let before = format!("  {} = getelementptr i8, ", base.expect("a base"));
    assert!(fast.contains(&before), "{ir}");
    // A large module is built from its lines, by a reader of our own.
    let native = [
        ("PERRY_INLINE_LOOP_HELPER", "0"),
        ("PERRY_LLVM_INPROCESS", "native"),
    ];
    let ir = function_of(source, "odd", &native);
    assert_eq!(marked(&ir), 1, "{ir}");
}
