// `push` of several values on a receiver whose kind only the run knows: every
// argument is evaluated before the receiver changes, a value waiting for its
// turn survives a collection, and a receiver that is no ordinary extensible
// array gives what the language says.
const id = (x: any): any => x;
const attempt = (name: string, f: () => any) => { let r: any; try { r = f(); } catch (e: any) { r = "throws " + e.name; } console.log(name, JSON.stringify(r)); };

const log: string[] = [];
const say = (s: string, v: any) => { log.push(s); return v; };
attempt("order", () => { const a = id([0]); return [a.push(say("a", a.length), say("b", a.push(9)), say("c", a.length)), a, log]; });
attempt("itself", () => { const a = id([1]); const n = a.push(a.length, a); return [n, a[2] === a, a.length]; });
attempt("throwing argument", () => { const a = id([1]); try { a.push(2, id(null).x); } catch { } return a; });
attempt("receiver replaced", () => { let a = id([1]); const first = a; a.push(2, (a = [7], 3)); return [first, a]; });
attempt("counts", () => { const a = id([]); return [a.push(1, 2, 3, 4), a.push(5, 6, 7, 8, 9), a.push(10, 11, 12, 13, 14, 15), a]; });
attempt("holes", () => { const a = id([, 1]); a.length = 4; return [a.push(5, 6, 7), a, 0 in a, 3 in a]; });

for (const [name, close] of [["frozen", Object.freeze], ["sealed", Object.seal], ["not extensible", Object.preventExtensions],
  ["fixed length", (a: any) => Object.defineProperty(a, "length", { writable: false })]] as [string, (a: any) => any][]) {
  const a = close(id([1]));
  attempt(name + " two", () => a.push(2, 3));
  attempt(name + " three", () => a.push(2, 3, 4));
  attempt(name + " five", () => a.push(2, 3, 4, 5, 6));
  attempt(name + " after", () => [a, a.length]);
}

attempt("proxy", () => {
  const seen: string[] = [];
  const p = id(new Proxy([1] as any[], { get: (t, k, r) => { seen.push("get " + String(k)); return Reflect.get(t, k, r); }, set: (t, k, v, r) => { seen.push("set " + String(k) + "=" + v); return Reflect.set(t, k, v, r); } }));
  return [p.push(2, 3), seen];
});
attempt("named property", () => { const a = id([1]); a.tag = "t"; const n = a.push(2, 3); a.push(4, 5, 6, 7); return [n, a, a.tag, Object.keys(a)]; });
attempt("own push", () => { const a = id([1]); a.push = (...v: any[]) => v.length * 10; return [a.push(1, 2), a.push(1, 2, 3), a.length]; });
attempt("subclass", () => { class S extends Array { push(...v: any[]) { return super.push(...v) * 100; } } const s = id(new S()); return [s.push(1, 2), s.length]; });
attempt("array-like", () => { const o = id({ length: 2, push: Array.prototype.push }); return [o.push("a", "b"), o]; });
attempt("no array", () => id(5).push(1, 2));

// Fresh objects and strings while the arrays grow: a value kept past a
// collection must still be that value.
let bad = 0;
for (let round = 0; round < 60; round++) {
  const a = id([]), b = id([]);
  for (let i = 0; i < 2000; i++) {
    a.push({ i }, "text " + i);
    a.push([i], "more " + i, { twice: i * 2 });
    b.push({ i }, "b" + i, [i], "c" + i, { i });
  }
  for (let i = 0; i < 2000; i++) {
    const at = i * 5;
    if (b[at].i !== i || b[at + 1] !== "b" + i || b[at + 2][0] !== i || b[at + 3] !== "c" + i || b[at + 4].i !== i) bad++;
    if (a[at].i !== i || a[at + 1] !== "text " + i || a[at + 2][0] !== i || a[at + 3] !== "more " + i || a[at + 4].twice !== i * 2) bad++;
  }
  if (a.length !== 10000 || b.length !== 10000) bad++;
}
console.log("kept", bad === 0);
