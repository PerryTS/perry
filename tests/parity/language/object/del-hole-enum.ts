// R-DEL-HOLE: after a delete (and a re-add) every reader of presence and
// order agrees: in, hasOwnProperty, keys, entries, JSON, spread, for-in,
// assign, structuredClone, getOwnPropertyNames, destructuring.
function mk(i: number): any { return { a: i, b: i + 1, c: i + 2, d: i + 3 }; }
function all(t: string, o: any) {
  const forin: string[] = []; for (const k in o) forin.push(k);
  const { b, ...rest } = o;
  console.log(t, "b" in o, Object.prototype.hasOwnProperty.call(o, "b"), Object.hasOwn(o, "d"), Object.keys(o).join(","),
    Object.entries(o).join(";"), JSON.stringify(o), JSON.stringify({ ...o }), forin.join(","),
    JSON.stringify(Object.assign({}, o)), JSON.stringify(structuredClone(o)), Object.getOwnPropertyNames(o).join(","),
    Object.values(o).join(","), b, JSON.stringify(rest), o.b, o.d);
}
const o = mk(1), p = mk(10);
o.late = 5;
all("o0", o);
delete o.b; all("o1", o);
delete o.d; delete o.late; all("o2", o);
o.d = 40; all("o3", o);
o.b = 20; o.late = 6; all("o4", o);
delete o.a; delete o.c; delete o.b; delete o.d; delete o.late; all("o5", o);
all("p", p);
