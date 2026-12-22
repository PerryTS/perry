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
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("pages.ts");
    std::fs::write(&entry, SOURCE).expect("write entry");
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
    if let Some(var) = switch {
        cmd.env(var, "0");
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
    let needle = format!("@perry_fn_pages_ts__{name}$spec_ta");
    let body = ir
        .split("\ndefine ")
        .find(|d| d.lines().next().is_some_and(|l| l.contains(&needle)))
        .unwrap_or_else(|| panic!("no {needle}"));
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
