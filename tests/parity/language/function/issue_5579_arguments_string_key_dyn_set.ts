// Regression test for #5579: a STRING-keyed write to an `arguments` object through an untyped
// receiver (`obj[name] = v` where `obj`/`name` are plain `any` parameters) must set the *named*
// property — not clobber element 0.
// Untyped receiver + untyped key — the exact shape test262 propertyHelper's
// isWritable(obj, name) uses: `obj[name] = v` reaches js_dyn_index_set with a
// NaN-boxed string index.
function set(obj: any, name: any, v: any): void { obj[name] = v; }
function get(obj: any, name: any): any { return obj[name]; }

// (A) defineProperty'd writable own property on `arguments`: the named write
// must update "gp" and leave element 0 (the first parameter) untouched.
(function () {
  Object.defineProperty(arguments, "gp", {
    value: 1001, writable: true, enumerable: true, configurable: true,
  });
  set(arguments, "gp", "X");
  console.log("A=" + arguments[0] + "," + (arguments as any)["gp"]);
}(1, 2, 3));

// (B) verifyProperty-style writable probe: read back through getOwnPropertyDescriptor.
(function () {
  Object.defineProperty(arguments, "p", {
    value: 7, writable: true, enumerable: true, configurable: true,
  });
  set(arguments, "p", "Y");
  const d = Object.getOwnPropertyDescriptor(arguments, "p");
  console.log("B=" + d!.value + "," + get(arguments, "p"));
}(10, 20));

// (C) a brand-new named property created via the dynamic write must persist.
(function () {
  set(arguments, "fresh", 99);
  console.log("C=" + arguments[0] + "," + (arguments as any)["fresh"]);
}(5, 6));

// (D) numeric string-keyed write to arguments still addresses the element.
(function () {
  set(arguments, "0", "Z");
  console.log("D=" + arguments[0]);
}(40, 41));

// (E) plain objects / arrays unaffected (no regression).
const o: any = {};
Object.defineProperty(o, "k", { value: 1, writable: true, configurable: true });
set(o, "k", "OK");
const a: any = [1, 2, 3];
set(a, "named", "NM");
console.log("E=" + o.k + "," + a.named + "," + a[0]);
