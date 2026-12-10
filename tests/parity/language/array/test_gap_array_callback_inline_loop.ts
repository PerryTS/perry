// `every` / `some` / `forEach` with an inline arrow: the callback protocol of
// ECMA-262 23.1.3.6 / .15 / .29 whatever the arrow captures and whatever it
// does to the array, the prototype chain or the heap while the loop runs.

const log: string[] = [];
const show = (label: string, value: unknown) => {
  console.log(label, String(value), log.join(" "));
  log.length = 0;
};
const churn = () => {
  let keep: unknown[] = [];
  for (let i = 0; i < 4000; i++) keep = [keep.length, { i }, "s" + i];
  (globalThis as any).gc?.();
  return keep.length;
};

// Arguments, early exit, truthiness that is not a boolean.
function args(a: string[], tag: string) {
  show("every args", a.every((v, i, arr) => { log.push(tag + v + i + (arr === a)); return v !== "b"; }));
  show("some args", a.some((v, i, arr) => { log.push(tag + v + i + (arr === a)); return v === "b"; }));
  show("forEach args", a.forEach((v, i, arr) => { log.push(tag + v + i + (arr === a)); }));
}
args(["a", "b", "c"], "t");
args([], "t");
function truthy(a: any[], seen: number[]) {
  show("every truthy", a.every((v) => { seen.push(1); return v; }));
  show("some truthy", a.some((v) => { seen.push(1); return v; }));
  show("seen", seen.length);
}
truthy([1, "x", {}, [], true, 1n, Symbol.iterator], []);
truthy([0, "", null, undefined, NaN, false, 0n], []);
truthy([1, "x", "", 2], []);

// A written capture, and one the loop's caller reads back.
function nameMatcher(ids: string[], scopes: string[]) {
  let last = 0;
  const ok = ids.every((id) => {
    for (let i = last; i < scopes.length; i++) {
      if (scopes[i] === id) { last = i + 1; return true; }
    }
    return false;
  });
  return ok + ":" + last;
}
show("captured write", nameMatcher(["a", "c"], ["a", "b", "c", "d"]));
show("captured write miss", nameMatcher(["c", "a"], ["a", "b", "c", "d"]));

// Calls through a captured argument.
type M = (x: number) => boolean;
const all = (ms: M[]) => (x: number) => ms.every((m) => m(x));
const any = (ms: M[]) => (x: number) => ms.some((m) => m(x));
const ms: M[] = [(x) => x > 1, (x) => x > 2, (x) => x < 9];
show("matchers", [0, 2, 3, 9, 10].map((x) => [all(ms)(x), any(ms)(x)]).join("|"));

// Lexical `this` and `new.target`.
class Holder {
  limit = 2;
  under(a: number[]) { return a.every((v) => v < this.limit); }
  over(a: number[]) { return a.some((v) => v > this.limit); }
  sum(a: number[]) { let s = 0; a.forEach((v) => { s += v * this.limit; }); return s; }
}
const h = new Holder();
show("lexical this", [h.under([0, 1]), h.under([0, 2]), h.over([1, 2]), h.over([3]), h.sum([1, 2, 3])]);
function NT(this: any, a: number[]) { this.r = a.every((_v) => new.target !== undefined); }
show("new.target", new (NT as any)([1, 2]).r);

// Holes are skipped; an explicit undefined is not.
function holes(tag: string) {
  const a: any[] = [1, , undefined, , 5];
  show("every holes", a.every((v, i) => { log.push(tag + i + v); return true; }));
  show("some holes", a.some((v, i) => { log.push(tag + i + v); return false; }));
  show("forEach holes", a.forEach((v, i) => { log.push(tag + i + v); }));
  const n = new Array(3);
  show("all holes", [n.every((_v) => { log.push(tag); return false; }), n.some((_v) => { log.push(tag); return true; })]);
}
holes("h");

// The bound is the length at entry; appended elements are not visited, removed
// ones are not either, and changed ones are read when reached.
function mutate(tag: string) {
  let a = [1, 2, 3];
  show("append", a.every((v) => { log.push(tag + v); a.push(v * 10); return true; }));
  show("append result", a);
  a = [1, 2, 3, 4];
  show("truncate", a.every((v) => { log.push(tag + v); a.length = 2; return true; }));
  a = [1, 2, 3, 4];
  show("pop", a.some((v) => { log.push(tag + v); a.pop(); return false; }));
  a = [1, 2, 3, 4];
  show("shift", a.forEach((v) => { log.push(tag + v); a.shift(); }));
  a = [1, 2, 3];
  show("write ahead", a.every((v, i) => { log.push(tag + v); if (i + 1 < a.length) a[i + 1] = v + 100; return true; }));
  a = [1, 2, 3, 4];
  show("delete ahead", a.every((v, i) => { log.push(tag + i + v); delete (a as any)[i + 1]; return true; }));
  const s: any[] = [1, , 3];
  show("fill a hole ahead", s.every((v, i) => { log.push(tag + i + v); if (i === 0) s[1] = "new"; return true; }));
  a = [1, 2, 3];
  show("shrink then grow", a.every((v, i) => { log.push(tag + i + v); if (i === 0) { a.length = 0; for (let k = 0; k < 40; k++) a.push(k); } return true; }));
  a = [1, 2, 3, 4, 5, 6];
  show("shrink then sparse", a.every((v, i) => { log.push(tag + i + v); if (i === 0) { a.length = 1; a[5000000] = 7; a[4] = 44; } return true; }));
  let b = Array.from({ length: 100 }, (_x, i) => i);
  show("large shrink then sparse", b.every((v, i) => { if (i > 0) log.push(tag + i + v); if (i === 0) { b.length = 0; b[4000000] = 1; b[60] = 6; } return true; }));
  let c = [1, 2, 3];
  show("rebind", c.every((v) => { log.push(tag + v); c = [9, 9, 9, 9]; return true; }));
}
mutate("m");

// The array turns exotic under the loop.
function exotic(tag: string) {
  const a: any[] = [1, 2, 3];
  show("getter ahead", a.every((v, i) => {
    log.push(tag + i + v);
    if (i === 0) Object.defineProperty(a, 1, { get() { log.push("get"); return "got"; }, configurable: true });
    return true;
  }));
  const b: any[] = [1, , 3];
  show("own prototype", b.every((v, i) => {
    log.push(tag + i + v);
    if (i === 0) Object.setPrototypeOf(b, Object.assign(Object.create(Array.prototype), { 1: "proto" }));
    return true;
  }));
  const c: any[] = [1, 2];
  Object.defineProperty(c, 0, { get() { log.push("get0"); return 7; } });
  show("getter at entry", c.some((v) => { log.push(tag + v); return v === 8; }));
  const f = Object.freeze([1, 2, 3]);
  show("frozen", f.every((v) => { log.push(tag + v); return v < 3; }));
  const named: any = [1, 2];
  named.extra = 5;
  show("named property", named.every((v: number) => { log.push(tag + v); return true; }));
}
exotic("x");

// Exceptions leave through the loop.
function thrower(a: number[], at: number) {
  const seen: number[] = [];
  try {
    a.every((v) => { seen.push(v); if (v === at) throw new Error("at " + v); return true; });
    return "none " + seen;
  } catch (e) {
    return (e as Error).message + " " + seen;
  } finally {
    seen.push(-1);
  }
}
show("throw", [thrower([1, 2, 3], 2), thrower([1, 2, 3], 9)].join("|"));
function throwingGetter(tag: string) {
  const a: any[] = [1, 2, 3];
  try {
    a.every((v, i) => {
      log.push(tag + v);
      if (i === 0) Object.defineProperty(a, 1, { get() { throw new Error("getter"); } });
      return true;
    });
  } catch (e) { log.push((e as Error).message); } finally { log.push("finally"); }
  show("throwing getter", "");
}
throwingGetter("g");

// thisArg is ignored by an arrow and still evaluated; a callback that is no
// function throws before the first element, on an empty array too.
function thisArg(tag: string) {
  const eff = () => { log.push("eff"); return { z: 1 }; };
  show("thisArg arrow", [1].every((v) => { log.push(tag + v); return true; }, eff()));
  show("thisArg function", [1, 2].some(function (this: any, v) { log.push(tag + v + this.z); return false; }, eff()));
  for (const bad of [undefined, null, 1, "s", {}] as any[]) {
    for (const m of ["every", "some", "forEach"] as const) {
      try { ([] as any[])[m](bad); log.push("no"); } catch (e) { log.push((e as Error).constructor.name); }
    }
    try { [1].every(bad); } catch (e) { log.push((e as Error).constructor.name); }
  }
  show("non-callable", "");
}
thisArg("a");

// Collections during the callback: array, closure, element and capture move.
function collects(n: number) {
  const objs = Array.from({ length: n }, (_v, i) => ({ id: i, name: "n" + i }));
  const seen: string[] = [];
  let total = 0;
  const e = objs.every((o, i, arr) => { churn(); total += o.id; seen.push(o.name); return arr[i] === o; });
  const s = objs.some((o, i, arr) => { churn(); total += o.id; return arr[i] !== o; });
  objs.forEach((o, i, arr) => { churn(); total += arr[i].id; seen.push(o.name); if (i < 3) arr.push({ id: 1000, name: "late" }); });
  return [e, s, total, seen.length, seen[n - 1], objs.length].join(",");
}
show("collects", collects(40));

// Receivers that are no plain Array.
function others(limit: number) {
  const typed = new Uint8Array([1, 2, 3]);
  show("typed array", [typed.every((v) => v < limit), typed.some((v) => v > limit)]);
  const f64 = new Float64Array([1.5, 2.5]);
  show("float array", [f64.every((v) => v < limit), f64.some((v) => v > limit)]);
  class Sub extends Array<number> { tag = "sub"; }
  const sub = Sub.from([1, 2, 3]) as Sub;
  show("subclass", [sub.every((v, _i, a) => v < limit && a === sub), sub.some((v) => v > limit)]);
  class Over extends Array<number> { every(): any { return "over" + limit; } }
  const over: number[] = new Over();
  show("overridden", over.every((v) => v < limit));
  const traps: string[] = [];
  const p: number[] = new Proxy([1, 2, 3], {
    get(t, k, r) { traps.push("get " + String(k)); return Reflect.get(t, k, r); },
    has(t, k) { traps.push("has " + String(k)); return Reflect.has(t, k); },
  });
  show("proxy", p.every((v) => v < limit));
  show("proxy traps", traps.join());
  const own: any = [1, 2];
  own.some = () => "own" + limit;
  show("own method", own.some((v: number) => v > limit));
  const relinked: any = Object.setPrototypeOf([1, 2], { every: () => "r", some: () => "q", forEach: () => "f" });
  show("relinked", [
    relinked.every((v: number) => v < limit),
    relinked.some((v: number) => v < limit),
    relinked.forEach((v: number) => { log.push("no" + v + limit); }),
  ]);
  const inherits: any[] = Object.setPrototypeOf([1, , 3], Object.assign(Object.create(Array.prototype), { 1: "in" }));
  show("inherited index", inherits.every((v) => { log.push("v" + v + limit); return true; }));
  const like: any = { length: 3, 0: 1, 2: 3 };
  show("array-like", Array.prototype.every.call(like, (v: any, i: number) => { log.push(i + ":" + v); return v < limit; }));
  for (const bad of [null, undefined] as any[]) {
    try { bad.every((v: number) => v < limit); } catch (e) { log.push((e as Error).constructor.name); }
  }
  show("nullish receiver", "");
}
others(4);

// Nested loops and the result in a condition.
function nested(a: number[][], k: number) {
  let hits = 0;
  if (a.every((r) => r.some((v) => v === k || (hits++, false)))) hits += 100;
  return hits;
}
show("nested", [nested([[1, 2], [3, 2]], 2), nested([[1, 2], [3]], 2), nested([], 2)]);
