// `recv.m(arg)` reads `m` before it evaluates `arg`: an argument that replaces
// the method does not change which function this call runs.
const replace = (o: any, m: string): number => {
  Object.defineProperty(o, m, { value: () => "replaced", configurable: true, writable: true });
  return 1;
};
const show = (name: string, call: () => unknown) => {
  try {
    console.log(name, call());
  } catch (e: any) {
    console.log(name, e.name);
  }
};

// The names that strings share with other objects.
show("array slice", () => { const a: any = [1, 2, 3]; return a.slice(replace(a, "slice")); });
show("typed array slice", () => { const a = [1, 2, 3]; return a.slice(replace(a, "slice")); });
show("array indexOf", () => { const a: any = [1, 2, 3]; return a.indexOf(replace(a, "indexOf")); });
show("array includes", () => { const a: any = [1, 2, 3]; return a.includes(replace(a, "includes")); });
show("array concat", () => { const a: any = [1, 2, 3]; return a.concat(replace(a, "concat")); });
show("array at", () => { const a: any = [1, 2, 3]; return a.at(replace(a, "at")); });
show("buffer slice", () => { const b: any = Buffer.from([1, 2, 3]); return b.slice(replace(b, "slice")); });
show("buffer indexOf", () => { const b: any = Buffer.from([1, 2, 3]); return b.indexOf(replace(b, "indexOf")); });
show("buffer toString", () => { const b: any = Buffer.from([1, 2, 3]); return b.toString("hex", replace(b, "toString")); });
show("buffer readUInt8", () => { const b: any = Buffer.from([1, 2, 3]); return b.readUInt8(replace(b, "readUInt8")); });
show("array buffer slice", () => { const b: any = new ArrayBuffer(3); return b.slice(replace(b, "slice")).byteLength; });
show("typed array", () => {
  const u: any = new Uint8Array([1, 2, 3]);
  return [u.subarray(replace(u, "subarray")).length, u.slice(replace(u, "slice")).length, u.fill(replace(u, "fill")).length];
});
class Bag {
  slice(a: any) { return "slice " + a; }
  includes(a: any) { return "includes " + a; }
}
show("class", () => { const o = new Bag(); return [o.slice(replace(o, "slice")), o.includes(replace(o, "includes"))]; });
show("class prototype", () => { const o: any = new Bag(); return o.slice(((Bag.prototype as any).slice = () => "new", 1)); });
show("object", () => { const o: any = { slice: (a: any) => "first " + a }; return o.slice((o.slice = () => "second", 1)); });

// Methods of collections, computed names and names that were the object's own.
show("map", () => { const m: any = new Map([[1, 2]]); return [m.get(replace(m, "get")), m.has(replace(m, "has"))]; });
show("set", () => { const s: any = new Set([1]); return s.has(replace(s, "has")); });
show("date", () => { const d: any = new Date(5); return d.setTime(replace(d, "setTime")); });
for (const m of ["map", "join", "push", "fill"]) {
  show("computed " + m, () => { const a: any = [1, 2, 3]; return a[m](replace(a, m)); });
}
show("own", () => { const m: any = new Map(); m.get = () => "own"; return m.get((m.get = () => "later", 1)); });
show("borrowed", () => { const a: any = [3, 4]; a.at = Array.prototype.indexOf; return a.at((a.x = 1, 4)); });

// A getter runs before the arguments, and a missing method is found after them.
const log = (s: string) => (console.log(s), 1);
show("getter", () => ({ get slice() { log("get"); return (a: any) => "got " + a; } } as any).slice(log("argument")));
show("missing", () => ({} as any).slice(log("argument")));
show("nullish", () => (undefined as any).slice(log("argument")));
show("string", () => ("abc" as any).slice(log("argument")));

// Arguments that allocate, on every kind of receiver.
let total = 0;
const churn = (i: number) => { const all: any[] = []; for (let j = 0; j < 20; j++) all.push({ i, j }); return all.length - 19; };
for (let i = 0; i < 200; i++) {
  const a: any = [i, 2, 3];
  const b: any = Buffer.from("abc");
  const s: any = "abc";
  total += a.slice(churn(i)).length + a.concat([churn(i)]).length + b.slice(churn(i)).length + s.slice(churn(i)).length;
}
console.log(total);
