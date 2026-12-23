// An own accessor on an array shadows the built-in member of its name,
// however it got there: a call reads the accessor (once, on the array) and
// calls what it returns.
const out: string[] = [];
const log = (s: any) => { out.push(String(s)); return s; };
function attempt(name: string, f: () => any) {
  let r: string;
  try { r = JSON.stringify(f()) ?? "undefined"; } catch (e: any) { r = e.constructor.name + ": " + e.message; }
  console.log(name, r, out.splice(0, out.length).join(","));
}
const inc = (x: number) => x + 1;
const got = (name: string, self: any) => {
  log("get " + name + self.length);
  return function (this: any, ...a: any[]) { return [name, this === self, a.length]; };
};

// (a) Object.defineProperty
attempt("define slice", () => { const a: any = [1, 2]; Object.defineProperty(a, "slice", { get() { return got("slice", this); } }); return a.slice(1); });
attempt("define map", () => { const a: any = [1, 2]; Object.defineProperty(a, "map", { get() { return got("map", this); } }); return a.map(inc); });
attempt("define concat", () => { const a: any = [1, 2]; Object.defineProperty(a, "concat", { get() { return got("concat", this); } }); return a.concat([3], 4); });

// (b) Object.defineProperties
attempt("defines slice", () => { const a: any = [1, 2]; Object.defineProperties(a, { slice: { get() { return got("slice", this); } } }); return a.slice(1); });
attempt("defines map", () => { const a: any = [1, 2]; Object.defineProperties(a, { map: { get() { return got("map", this); } } }); return a.map(inc); });
attempt("defines concat", () => { const a: any = [1, 2]; Object.defineProperties(a, { concat: { get() { return got("concat", this); } } }); return a.concat([3], 4); });

// (c) through an alias: a second binding, a field, a parameter
const shadow = (t: any, k: string) => { Object.defineProperty(t, k, { get() { return got(k, this); }, configurable: true }); };
attempt("alias slice", () => { const a: any = [1, 2]; const b = a; Object.defineProperty(b, "slice", { get() { return got("slice", this); } }); return a.slice(1); });
attempt("alias map", () => { const a: any = [1, 2]; const o = { f: a }; Object.defineProperty(o.f, "map", { get() { return got("map", this); } }); return a.map(inc); });
attempt("alias concat", () => { const a: any = [1, 2]; const o = [a]; Object.defineProperties(o[0], { concat: { get() { return got("concat", this); } } }); return a.concat([3], 4); });
attempt("param slice", () => { const a: any = [1, 2]; shadow(a, "slice"); return a.slice(1); });
attempt("param map", () => { const a: any = [1, 2]; shadow(a, "map"); return a.map(inc); });
attempt("param concat", () => { const a: any = [1, 2]; shadow(a, "concat"); return a.concat([3], 4); });

// (d) on an instance of an Array subclass
class A extends Array<any> {}
attempt("subclass slice", () => { const a: any = new A(); a.push(1, 2); Object.defineProperty(a, "slice", { get() { return got("slice", this); } }); return a.slice(1); });
attempt("subclass map", () => { const a: any = new A(); a.push(1, 2); Object.defineProperty(a, "map", { get() { return got("map", this); } }); return a.map(inc); });
attempt("subclass concat", () => { const a: any = new A(); a.push(1, 2); Object.defineProperties(a, { concat: { get() { return got("concat", this); } } }); return a.concat([3], 4); });

// The accessors of an object literal: Object.assign reads them and stores
// the value, the descriptors carry them over.
const lit = {
  get slice() { return got("slice", this); },
  get map() { return got("map", this); },
  get concat() { return got("concat", this); },
  length: 9,
};
attempt("assign slice", () => { const a: any = [1, 2]; const { length, ...rest } = Object.getOwnPropertyDescriptors(lit); Object.defineProperties(a, rest); return a.slice(1); });
attempt("assign map", () => { const a: any = [1, 2]; Object.assign(a, { get map() { log("read"); return (...x: any[]) => ["map", x.length]; } }); return a.map(inc); });
attempt("assign concat", () => { const a: any = [1, 2]; Object.assign(a, { ...{ get concat() { log("read"); return (...x: any[]) => ["concat", x.length]; } } }); return a.concat([3], 4); });
attempt("descriptors map", () => { const a: any = [1, 2]; Object.defineProperty(a, "map", Object.getOwnPropertyDescriptor(lit, "map")!); return a.map(inc); });
attempt("descriptors concat", () => { const a: any = [1, 2]; Object.defineProperty(a, "concat", Object.getOwnPropertyDescriptor(lit, "concat")!); return a.concat([3], 4); });

// An array nothing shadows keeps the built-ins beside them.
attempt("plain", () => { const a: any = [1, 2]; return [a.slice(1), a.map(inc), a.concat([3], 4)]; });
