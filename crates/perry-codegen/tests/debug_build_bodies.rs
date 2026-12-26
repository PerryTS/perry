//! A debug build (`-O0`) lowers a source function to one body: none of the
//! bodies that only make the program faster exist, and nothing names one.

use perry_codegen::{compile_module, CompileOptions};
use perry_diagnostics::SourceCache;
use perry_hir::lower_module;
use perry_parser::parse_typescript_with_cache;

const SOURCE: &str = r#"
class Point {
  x: number;
  y: number;
  constructor(x: number, y: number) { this.x = x; this.y = y; }
  norm(): number { return this.x * this.x + this.y * this.y; }
  bump(): void { this.x = this.x + 1; }
}
function scale(a: number, b: number): number { return a * b + 1; }
function fill(out: Float64Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { out[i] = i * 2; s += out[i]; }
  return s;
}
function counter(items: number[]): number {
  let total = 0;
  const add = (v: number) => { total += v; };
  for (const v of items) add(v);
  items.forEach((v) => { total += v; });
  return total;
}
class Grid {
  cells: number[];
  width: number;
  constructor(width: number) { this.width = width; this.cells = [1, 2, 3, 4]; }
  get area(): number { return this.width * this.width; }
  at(i: number): number { return this.cells[i]; }
  sum(): number { let s = 0; for (let i = 0; i < this.cells.length; i++) s += this.at(i); return s; }
  near(p: Point, by?: number): number { return by === undefined ? p.x + this.width : p.y + by; }
}
// Its receiver is a parameter: the call asks for the typed receiver body.
function use(p: Point): number { return p.norm(); }
const points: Point[] = [new Point(1, 2), new Point(3, 4)];
let norms = 0;
for (const q of points) { norms += use(q) + q.norm(); }
const grid = new Grid(2);
console.log(norms, grid.area, grid.sum(), grid.near(points[0]), grid.near(points[1], 3));
const p = new Point(1, 2);
p.bump();
const data = new Float64Array(16);
console.log(p.norm(), scale(3, 4), fill(data, 16), counter([1, 2, 3]));
"#;

/// The suffixes of a second body of a source function.
const SECOND_BODIES: [&str; 6] = [
    "$spec_",
    "$pshape",
    "$ptr_arrays",
    "$trusted_boxes",
    "$typed_",
    "$pshape_args",
];

/// The function symbols the text calls or takes and nothing defines or declares.
fn absent_bodies(ir: &str) -> Vec<String> {
    fn symbol(text: &str) -> &str {
        if let Some(quoted) = text.strip_prefix('"') {
            return quoted.split('"').next().unwrap();
        }
        let end = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.' | '-')))
            .unwrap_or(text.len());
        &text[..end]
    }
    let mut known = std::collections::BTreeSet::new();
    let mut named = std::collections::BTreeSet::new();
    for line in ir.lines() {
        let introduces =
            line.starts_with("define ") || line.starts_with("declare ") || line.starts_with('@');
        for (i, part) in line.split('@').skip(1).enumerate() {
            let set = if introduces && i == 0 {
                &mut known
            } else {
                &mut named
            };
            set.insert(symbol(part).to_string());
        }
    }
    named
        .difference(&known)
        .filter(|name| name.contains('$'))
        .cloned()
        .collect()
}

fn ir() -> String {
    let mut cache = SourceCache::new();
    let parsed = parse_typescript_with_cache(SOURCE, "bodies.ts", &mut cache).unwrap();
    let module = lower_module(&parsed.module, "bodies", "bodies.ts").unwrap();
    let options = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".into(),
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
}

/// Its own process per level: the level is read from the environment.
#[test]
fn a_debug_build_has_one_body_per_function() {
    const CHILD: &str = "PERRY_TEST_DEBUG_BODIES_CHILD";
    if let Ok(level) = std::env::var(CHILD) {
        let ir = ir();
        let absent = absent_bodies(&ir);
        assert!(
            absent.is_empty(),
            "-O{level} names absent bodies: {absent:?}"
        );
        let found: Vec<&str> = SECOND_BODIES
            .into_iter()
            .filter(|suffix| ir.contains(suffix))
            .collect();
        if level == "0" {
            assert!(found.is_empty(), "second bodies at -O0: {found:?}");
        } else {
            // The control: the source does ask for them.
            assert!(ir.contains("$typed_f64_recv"), "no typed receiver body");
            for suffix in ["$spec_", "$pshape", "$typed_"] {
                assert!(found.contains(&suffix), "{suffix} at -O{level}: {found:?}");
            }
        }
        return;
    }
    for level in ["0", "s"] {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["a_debug_build_has_one_body_per_function", "--nocapture"])
            .env(CHILD, level)
            .env("PERRY_LL_OPT_LEVEL", level)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "-O{level}: {}{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
    }
}
