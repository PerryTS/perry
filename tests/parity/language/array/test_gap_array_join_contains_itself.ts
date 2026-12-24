// An array that is being joined gives an empty string where it is met again:
// join, toString and toLocaleString share one list of the arrays in progress.
const p = (name: string, f: () => any) => {
  try { console.log(name, JSON.stringify(f())); } catch (e: any) { console.log(name, e.name, String(e.message).slice(0, 60)); }
};
const self = (...items: any[]) => { const a: any[] = [...items]; a.push(a); return a; };

const forms: Array<[string, (a: any) => any]> = [
  ["join", (a) => a.join()],
  ["join -", (a) => a.join("-")],
  ["toString", (a) => a.toString()],
  ["String", (a) => String(a)],
  ["template", (a) => `<${a}>`],
  ["+", (a) => a + "!"],
  ["+ left", (a) => "!" + a],
  ["+ number", (a) => a + 1],
  ["+=", (a) => { let s: any = ">"; s += a; return s; }],
  ["concat", (a) => "".concat(a, a)],
  ["toLocaleString", (a) => a.toLocaleString()],
  ["key", (a) => Object.keys({ [a]: 1 })],
  ["key store", (a) => { const o: any = {}; o[a] = 1; return [Object.keys(o), a in o, o[a]]; }],
  ["Number", (a) => String(Number(a))],
  ["compare", (a) => [a == a.join(), a < "z", a > "z"]],
  ["includes", (a) => "x".includes(a)],
  ["Array.prototype.join.call", (a) => Array.prototype.join.call(a, "/")],
  ["Array.prototype.toString.call", (a) => Array.prototype.toString.call(a)],
  ["split", (a) => "a1,2,b".split(a)],
  ["Error", (a) => new Error(a).message],
];
for (const [name, f] of forms) {
  p(name + ": last", () => f(self(1, 2)));
  p(name + ": only", () => f(self()));
  p(name + ": twice", () => { const a: any[] = ["x"]; a.push(a, "y", a); return f(a); });
  p(name + ": two arrays", () => { const a: any[] = [1], b: any[] = [2, a]; a.push(b); return [f(a), f(b)]; });
  p(name + ": three arrays", () => { const a: any[] = [1], b: any[] = [2], c: any[] = [3, a, b]; a.push(b); b.push(c); return [f(a), f(b), f(c)]; });
  p(name + ": through an object", () => { const a: any[] = [1]; a.push({ toString: () => "o" + a }); return f(a); });
  p(name + ": through a join in toString", () => { const a: any[] = [1]; a.push({ toString: () => "[" + a.join("+") + "]" }, 3); return f(a); });
  p(name + ": the same array twice, no cycle", () => { const b = [7, 8]; return f([b, b, [b, [b]]]); });
}

// The element store and the update of a variable.
{ const a: any = [1]; a[0] = a; a[0] += 6; console.log(a[0]); }
{ let a: any = [1, 2]; a.push(a); a += 1; console.log(a); }

// An array-like, a proxy, a subclass and a hole.
const like: any = { length: 3, 0: "a" }; like[1] = like; like[2] = "c"; like.toString = Array.prototype.join;
p("array-like", () => Array.prototype.join.call(like, "."));
p("array-like String", () => String(like));
p("proxy", () => { const a: any[] = [1]; const q: any = new Proxy(a, {}); a.push(q); return [q.join(), a.join("-"), String(q)]; });
p("subclass", () => { class S extends Array {} const s: any = new S(); s.push(1, s, 2); return [String(s), s.join("_"), `${s}`]; });
p("holes", () => { const a: any[] = [, 1, , 2]; a[2] = a; return [String(a), a.join("|")]; });
p("getter", () => { const a: any[] = [1, 2, 3]; Object.defineProperty(a, 1, { get() { return "g" + a.join("+"); } }); return [a.join(), String(a)]; });

// A throw in the middle leaves no array in progress.
for (const throwing of [
  { toString() { throw new RangeError("mine"); } },
  { toString: () => ({}), valueOf: () => ({}) },
  Symbol("s"),
] as any[]) {
  const a: any[] = [1, throwing, 3], outer: any[] = [a, 9];
  p("throws", () => outer.join());
  p("throws, String", () => String(outer));
  a[1] = "ok";
  p("after the throw", () => [outer.join(), a.join("-"), String(outer), outer.toLocaleString()]);
}
p("caught inside", () => {
  const a: any[] = [1];
  a.push({ toString() { try { return [{ toString() { throw 1; } }].join(); } catch { return "caught " + a.join(); } } }, a, 4);
  return [a.join(), a.join("-")];
});
for (const [name, join] of [["join", (a: any) => a.join()], ["String", (a: any) => String(a)], ["toString", (a: any) => a.toString()], ["toLocaleString", (a: any) => a.toLocaleString()]] as Array<[string, (a: any) => string]>) {
  // An element catches its own throw, and the array comes after it.
  p("caught by the element, " + name, () => {
    const a: any[] = [1, { toString() { try { throw new Error("own"); } catch (e: any) { return "<" + e.message + ">"; } } }];
    a.push(a, { toString() { try { return [{ toString() { throw 1; } }].join(); } catch { return "<inner>"; } } }, a, [a, 2]);
    return [join(a), join(a)];
  });
  p("caught outside, " + name, () => {
    let throws = true; const a: any[] = [1]; a.push(a, { toString() { if (throws) throw new Error("out"); return "in"; } }, a, 3);
    let caught = ""; for (let i = 0; i < 3; i++) try { join(a); } catch (e: any) { caught += e.message; }
    throws = false; return [caught, join(a), join([a, a])];
  });
}
p("locale throws", () => { const a: any[] = [{ toLocaleString() { throw new TypeError("l"); } }, 2]; try { a.toLocaleString(); } catch {} a[0] = 1; return a.toLocaleString(); });

p("the separator's toString joins", () => {
  const a: any[] = [1, 2]; let n = 0;
  return a.join({ toString() { return n++ ? "?" : a.join("+"); } } as any);
});
p("a method of an element", () => {
  const a: any[] = [1, 2, 3]; a[1] = { toString() { return "own" + a.join(); } };
  return [String(a), a.join()];
});

// Nesting without a cycle.
const nest = (n: number) => { let a: any = [1]; for (let i = 1; i < n; i++) a = [a]; return a; };
p("nested 500", () => [String(nest(500)), nest(500).join(), nest(500) + "", nest(300).toLocaleString()]);
for (const [name, f] of forms.slice(0, 6)) p("nested deep, " + name, () => f(nest(300_000)));
p("nested deep, toLocaleString", () => nest(300_000).toLocaleString());
p("after deep nesting", () => { const a = self(1); return [String(a), a.join("-"), String([a, a])]; });
