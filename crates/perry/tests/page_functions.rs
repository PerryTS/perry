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
fn function(name: &str, switch: Option<&str>) -> String {
    function_of(SOURCE, name, switch.map(|s| (s, "0")))
}

/// [`function`] of any program, with one variable of the environment set.
fn function_of(source: &str, name: &str, env: Option<(&str, &str)>) -> String {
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
    if let Some((var, value)) = env {
        cmd.env(var, value);
    }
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
    // The specialized entry, else the one of the function's typed signature.
    let entry = |suffix: &str| {
        let needle = format!("@perry_fn_pages_ts__{name}{suffix}");
        ir.split("\ndefine ")
            .find(|d| d.lines().next().is_some_and(|l| l.contains(&needle)))
    };
    let body = entry("$spec_ta")
        .or_else(|| entry("$sig"))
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
/// the binding holds, and any other value is converted.
#[test]
fn an_extent_read_from_an_element_keeps_its_word() {
    let on = function("lower", None);
    assert!(
        blocks(&on, "int.twin.done").contains("phi i32")
            && blocks(&on, "int.twin.convert").contains("fptosi"),
        "{on}"
    );
    let off = function("lower", Some("PERRY_INT_TWIN"));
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
    let on = function_of(source, "last", None);
    assert!(blocks(&on, exit).contains("store i1"), "{on}");
    let stale = function_of(source, "last", Some(("PERRY_FACTS_SABOTAGE", "iomstale")));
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
    let on = function_of(source, "raise", None);
    assert!(blocks(&on, resume).contains("store i1"), "{on}");
    assert!(!on.contains("u32.local.verify_miss"), "{on}");
    let stale = function_of(source, "raise", Some(("PERRY_FACTS_SABOTAGE", "iomstale")));
    assert!(blocks(&stale, resume).contains("store double"), "{stale}");
    assert!(!blocks(&stale, resume).contains("store i1"), "{stale}");
    let check = function_of(source, "raise", Some(("PERRY_VERIFY_FACTS", "1")));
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
