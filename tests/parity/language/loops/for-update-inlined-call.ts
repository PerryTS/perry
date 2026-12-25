// A `for` update runs after the body, so nothing may be placed in front of it.
// An inlined call that needs its argument, its callee's constants or its extra
// arguments evaluated first lost them there: the loop threw, ended with a wrong
// value or never ended. The other places a call can stand are controls.
const log: string[] = [];
const say = (t: string, v: any): any => { log.push(t); return v; };
const show = (n: string, f: () => any) => { let r: any; log.length = 0; try { r = JSON.stringify(f()); } catch (e: any) { r = e.name + ": " + e.message; } console.log(n, r, log.join(",")); };
type O = { i: number };
function dec(o: O): number { return --o.i; }
function step(x: any): any { return x.length < 4 ? x + "c" : x.length; }
function incAny(x: any): any { return x + 1; }
function pre(n: number): number { return ++n; }
function viaConst(o: any): any { const t = o.i - 1; return (o.i = t); }
function two(a: any, b?: any): any { return b === undefined ? a + 1 : a + b; }
const arrow = (x: any): any => x + 1;
const arrowO = (o: any): any => --o.i;
class Box { i = 2; by(d: any): any { return (this.i -= d); } static dn(o: any): any { return --o.i; } }

show("issue 1", () => { const o = { i: 2 }; let j = 0, s = 0; for (; o.i >= 0; dec(o), j = o.i) s += o.i; return [j, s]; });
show("issue 2", () => { let x: any = "ab", y: any = "", n = 0; for (; typeof x === "string"; x = step(x), y = x) n++; return [y, n]; });
show("call only", () => { const o = { i: 2 }; let s = 0; for (; o.i >= 0; dec(o)) s += o.i; return s; });
show("assign call", () => { let i: any = 0, n = 0; for (; i < 3; i = incAny(i)) if (++n > 9) break; return [i, n]; });
show("assign call, comma", () => { let i: any = 0, j: any = 9, n = 0; for (; i < 3; i = incAny(i), j = i) if (++n > 9) break; return [i, j, n]; });
show("call last", () => { let i: any = 0, j = 0, n = 0; for (; i < 3; j++, i = incAny(i)) if (++n > 9) break; return [i, j, n]; });
show("param written", () => { let i = 0, j = 0, n = 0; for (; i < 3; i = pre(i), j += i) if (++n > 9) break; return [i, j, n]; });
show("callee const", () => { const o = { i: 2 }; let j = 0, s = 0, n = 0; for (; o.i >= 0; viaConst(o), j++) { s += o.i; if (++n > 9) break; } return [j, s, n]; });
show("missing argument", () => { let i: any = 0, n = 0; for (; i < 3; i = two(i), n += 0) if (++n > 9) break; return [i, n]; });
show("extra argument", () => { let i: any = 0, n = 0; for (; i < 2; i = (incAny as any)(i, say("extra", 1)), n += 0) if (++n > 9) break; return [i, n]; });
show("argument with effect", () => { let i: any = 0, k = 0, n = 0; for (; i < 6; i = two(i, ++k), n += 0) if (++n > 9) break; return [i, k, n]; });
show("two calls", () => { let i: any = 0, j: any = 5, n = 0; for (; i < 3; i = incAny(i), j = incAny(j)) if (++n > 9) break; return [i, j, n]; });
show("two calls, one expression", () => { let i: any = 0, n = 0; for (; i < 9; i = incAny(i) + arrow(i), n += 0) if (++n > 9) break; return [i, n]; });
show("nested call", () => { let i: any = 0, n = 0; for (; i < 6; i = incAny(incAny(i)), n += 0) if (++n > 9) break; return [i, n]; });
show("nested comma", () => { const o = { i: 2 }; let j = 0, n = 0; for (; o.i >= 0; ((dec(o), n++), (j = o.i, 0))) if (n > 9) break; return [j, n]; });
show("conditional", () => { let i: any = 0, n = 0; for (; i < 6; i = n % 2 ? incAny(i) : two(i, 2), n += 0) if (++n > 9) break; return [i, n]; });
show("condition of conditional", () => { let i: any = 0, n = 0; for (; i < 6; i = incAny(i) > 3 ? i + 3 : i + 1, n += 0) if (++n > 9) break; return [i, n]; });
show("logical", () => { let i: any = 0, n = 0; for (; i < 4; i = incAny(i) || 0, n += 0) if (++n > 9) break; return [i, n]; });
show("arrow", () => { let i: any = 0, n = 0; for (; i < 3; i = arrow(i), n += 0) if (++n > 9) break; return [i, n]; });
show("arrow object", () => { const o: any = { i: 2 }; let j = 0; for (; o.i >= 0; arrowO(o), j = o.i); return j; });
show("method", () => { const b = new Box(); const o: any = 1; let j = 0, n = 0; for (; b.i >= 0; b.by(o), j = b.i) if (++n > 9) break; return [j, n]; });
show("static method", () => { const o = { i: 2 }; let j = 0, n = 0; for (; o.i >= 0; Box.dn(o), j = o.i) if (++n > 9) break; return [j, n]; });
show("array index", () => { const a = [4, 3, 2, 1]; let k: any = 0, s: any = 0, n = 0; for (; k < 3; k = incAny(k), s += a[k]) if (++n > 9) break; return [k, s, n]; });
show("continue", () => { let i: any = 0, j = 0, n = 0; for (; i < 4; i = incAny(i), j += i) { if (++n > 9) break; if (i % 2) continue; } return [i, j, n]; });
show("labeled", () => { let i: any = 0, n = 0; outer: for (; i < 3; i = incAny(i), n += 0) { for (let k: any = 0; k < 3; k = incAny(k), n += 0) { if (++n > 20) break outer; if (k === 1) continue outer; } } return [i, n]; });
show("let per iteration", () => { const fs: any[] = []; for (let i: any = 0; i < 3; i = incAny(i), i += 0) { fs.push(() => i); if (fs.length > 9) break; } return fs.map((f) => f()); });
show("init", () => { let j: any, i: any; for (j = incAny(1), i = incAny(j); i < 5; i++); return [i, j]; });
show("condition", () => { let i: any = 0, j: any = 0, n = 0; for (; (j = incAny(i), j < 4); i++) if (++n > 9) break; return [i, j, n]; });
show("while", () => { let i: any = 0, j: any = 0, n = 0; while ((i = incAny(i), j = i, i < 4)) if (++n > 9) break; return [i, j, n]; });
show("do while", () => { let i: any = 0, j: any = 0, n = 0; do { if (++n > 9) break; } while ((i = incAny(i), j = i, i < 4)); return [i, j, n]; });
show("return", () => { const o = { i: 2 }; let j = 0; return (dec(o), j = o.i, [j, incAny(j)]); });
show("statement", () => { const o = { i: 2 }; let j = 0; dec(o), (j = o.i); return [j, o.i]; });
show("if", () => { let i: any = 1, j: any = 0; if ((i = incAny(i), j = i, j > 1)) j += 10; return [i, j]; });
show("switch", () => { let i: any = 1, j: any = 0; switch ((i = incAny(i), j = i)) { case 2: j = 20; } return [i, j]; });
show("order", () => { let i: any = 0, n = 0; for (; i < 2; i = two(say("a", i), say("b", 1)), say("c", 0)) if (++n > 9) break; return [i, n]; });
