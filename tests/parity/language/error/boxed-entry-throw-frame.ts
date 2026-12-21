// A function whose body always throws is reached through its boxed entry when
// called as a value; the stack names it once, while real recursion and two
// distinct same-named functions keep every frame.
function names(e: any): string[] {
  return String(e.stack).split("\n").slice(1).map((l: string) => l.trim().split(" ")[1]);
}
function add(a: number, b: number): number { throw new Error("x"); }
function indirect(fs: Array<(a: number, b: number) => number>) { const f = fs[0]; return f(1, 2); }
try { indirect([add]); } catch (e: any) { console.log(names(e).slice(0, 2).join(",")); }
function plain(a: any) { throw new Error("z"); }
try { [1].map(plain); } catch (e: any) { console.log(names(e).filter((n) => n === "plain").length); }
function down(n: number): number { if (n === 0) throw new Error("d"); const g = down; return g(n - 1) + 1; }
try { down(3); } catch (e: any) { console.log(names(e).filter((n) => n === "down").length); }
const r = (n: number): number => { if (n === 0) throw new Error("r"); return r(n - 1) + 1; };
try { r(3); } catch (e: any) { console.log(names(e).filter((n) => n === "r").length); }
const inner = { same: (x: any) => { throw new Error("s"); } };
const outer = { same: (x: any) => inner.same(x) + 1 };
try { outer.same(1); } catch (e: any) { console.log(names(e).filter((n) => n.endsWith("same")).length); }
function mkInner() { const same = (y: any) => { throw new Error("u"); }; return same; }
const innerSame = mkInner();
function mkOuter() { const same = (y: any) => innerSame(y) + 1; return same; }
try { mkOuter()(1); } catch (e: any) { console.log(names(e).filter((n) => n === "same").length); }
