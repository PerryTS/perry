//! A debug build has one body per source function whether the whole-program
//! facts are there, are switched off, or ran out of work: each compiles, and
//! each prints what a default build prints.

use std::path::Path;
use std::process::Command;

fn clean(cmd: &mut Command) -> &mut Command {
    for (key, _) in std::env::vars() {
        // The runtime a developer or a build bot points the compiler at stays.
        if key.starts_with("PERRY_") && key != "PERRY_RUNTIME_DIR" {
            cmd.env_remove(key);
        }
    }
    cmd
}

fn output(dir: &Path, name: &str, flags: &[&str], env: &[(&str, &str)]) -> String {
    let exe = dir.join(format!("{name}.exe"));
    let out = clean(&mut Command::new(env!("CARGO_BIN_EXE_perry")))
        .current_dir(dir)
        .env("PERRY_NO_CACHE", "1")
        .envs(env.iter().copied())
        .args(["compile", "main.ts"])
        .args(flags)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("compile");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name}: compile failed\n{err}");
    let ran = clean(&mut Command::new(&exe)).output().expect("run");
    assert!(ran.status.success(), "{name}: run failed: {:?}", ran.status);
    String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n")
}

/// A function or method per kind of second body a default build makes: typed
/// and typed receiver, proven receiver and arguments, index, `undefined`
/// default, cached arrays, trusted captures.
const SOURCE: &str = r#"
class Point {
  x: number; y: number;
  constructor(x: number, y: number) { this.x = x; this.y = y; }
  norm(): number { return this.x * this.x + this.y * this.y; }
  scaled(k: number): number { return this.x * k + this.y; }
  dot(o: Point): number { return this.x * o.x + this.y * o.y; }
  get twice(): number { return this.x + this.x; }
  bump(): void { this.x = this.x + 1; }
}
class Far extends Point { z = 9; norm(): number { return super.norm() + this.z; } }
class Grid {
  cells: number[]; width: number;
  constructor(width: number) { this.width = width; this.cells = []; for (let i = 0; i < width * width; i++) this.cells.push(i * 0.5); }
  at(i: number): number { return this.cells[i]; }
  sum(): number { let s = 0; for (let i = 0; i < this.cells.length; i++) s += this.at(i); return s; }
  near(p: Point, by?: number): number { return by === undefined ? p.x + this.width : p.y + by; }
}
class Plain { double(a: number): number { return a * 2; } same(a: string, b: string): boolean { return a === b; } }
function use(p: Point): number { return p.norm() + p.scaled(3); }
function scale(a: number, b: number): number { return a * b + 1; }
function fill(out: Float64Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) { out[i] = i * 2; s += out[i]; } return s; }
function counter(items: number[]): number { let total = 0; const add = (v: number) => { total += v; }; for (const v of items) add(v); items.forEach((v) => { total += v; }); return total; }
const ps: Point[] = [new Point(1, 2), new Far(3, 4), new Point(5, 6)];
let t = 0;
for (const p of ps) { p.bump(); t += use(p) + p.norm() + p.dot(ps[0]) + p.twice; }
const own = new Point(2, 3), grid = new Grid(4), plain = new Plain();
console.log(t, own.norm(), own.twice, own.scaled(2));
console.log(grid.sum(), grid.near(own), grid.near(own, 7), plain.double(4), plain.same("a", "b"));
console.log(scale(3, 4), fill(new Float64Array(16), 16), counter([1, 2, 3]));
const loose: any = new Point(1, 1); loose.x = "s";
console.log(loose.scaled(2), loose.twice);
"#;

#[test]
fn a_debug_build_compiles_with_without_and_short_of_facts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), SOURCE).unwrap();
    let expected = output(dir.path(), "default", &[], &[]);
    for (name, env) in [
        ("on", &[][..]),
        ("off", &[("PERRY_FACTS_MODE", "off")]),
        ("short", &[("PERRY_FACTS_MAX_WORK", "1")]),
    ] {
        assert_eq!(
            output(dir.path(), name, &["--debug"], env),
            expected,
            "{name}"
        );
    }
}
