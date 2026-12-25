// `delete` through an optional chain removes the member the chain reaches, and is `true` where the chain stops.
const show = (name: string, run: () => unknown) => {
  try {
    console.log(name, JSON.stringify(run()));
  } catch (error: any) {
    console.log(name, error.name);
  }
};
const none: any = null;
const missing: any = undefined;
const log: string[] = [];
const note = <T,>(name: string, value: T): T => (log.push(name), value);

show("member", () => { const o: any = { x: 1, y: 2 }; return [delete o?.x, o]; });
show("computed", () => { const o: any = { x: 1, y: 2 }; const k = "x"; return [delete o?.[k], o]; });
show("literal key", () => { const o: any = { x: 1, y: 2 }; return [delete o?.["y"], o]; });
show("deeper", () => { const a: any = { b: { c: 1, d: 2 } }; return [delete a?.b.c, a]; });
show("two links", () => { const a: any = { b: { c: 1, d: 2 } }; return [delete a?.b?.["c"], a]; });
show("parenthesised", () => { const o: any = { x: 1, y: 2 }; return [delete (o?.x), o]; });
show("parenthesised twice", () => { const o: any = { x: 1, y: 2 }; return [delete ((o?.x)), o]; });
show("parenthesised base", () => { const a: any = { b: { c: 1 } }; return [delete (a?.b).c, a]; });
show("asserted", () => { const a: any = { b: { c: 1 } }; return [delete a?.b!.c, a]; });
show("typed", () => { const o = { x: 1, y: 2 } as { x?: number; y: number } | null; return [delete o?.x, o]; });
show("after a call", () => { const o: any = { x: 1, y: 2 }; const f = () => o; return [delete f?.().x, o]; });
show("null head", () => [delete none?.x, delete none?.x.y.z, delete none?.[note("skipped", "x")]]);
show("undefined head", () => [delete missing?.x, delete missing?.[0]]);
show("stops inside", () => { const a: any = { b: null }; return [delete a?.b?.c, delete a.b?.c.d, a]; });
show("throws inside", () => { const a: any = {}; return delete a?.b.c; });
show("missing key", () => { const o: any = { x: 1 }; return [delete o?.y, o]; });
show("array", () => { const list: any = [1, 2, 3]; return [delete list?.[1], list, 1 in list, list.length]; });
show("typed array", () => { const list: any = new Uint8Array(2); return [delete list?.[5]]; });
show("symbol", () => { const s = Symbol("s"); const o: any = { [s]: 1 }; return [delete o?.[s], s in o]; });
show("function", () => { const f: any = () => 0; f.x = 1; return [delete f?.x, "x" in f]; });
show("class static", () => { class C { static x = 1; } return [delete (C as any)?.x, "x" in C]; });
show("prototype", () => { class C { m() {} } return [delete (C.prototype as any)?.m, "m" in C.prototype]; });

show("order", () => {
  log.length = 0;
  const o: any = { get b() { log.push("get b"); return { x: 1 }; } };
  const result = delete note("head", o)?.b?.[note("key", "x")];
  return [result, log];
});
show("key once", () => {
  let reads = 0;
  const key = { toString() { reads++; return "x"; } };
  const o: any = { x: 1 };
  return [delete o?.[key as any], reads, o];
});

const frozen = (): any => Object.freeze({ x: 1 });
show("frozen", () => delete frozen()?.x);
show("frozen by a function", () => { const o = frozen(); return [Reflect.deleteProperty(o, "x"), delete o?.y]; });
show("not configurable", () => { const o: any = Object.defineProperty({}, "x", { value: 1 }); return delete o?.x; });
show("array length", () => { const list: any = []; return delete list?.length; });

show("proxy", () => {
  const seen: string[] = [];
  const target: any = { a: { x: 1 }, x: 1 };
  const proxy: any = new Proxy(target, {
    get(t, key) { seen.push(`get ${String(key)}`); return t[key as string]; },
    deleteProperty(t, key) { seen.push(`delete ${String(key)}`); return delete t[key as string]; },
  });
  return [delete proxy?.x, delete proxy?.a.x, seen, target];
});
show("proxy refuses", () => delete (new Proxy({}, { deleteProperty: () => false }) as any)?.x);
show("in a condition", () => { const o: any = { x: 1 }; if (delete o?.x) return ["deleted", o]; return o; });
show("negated", () => { const o: any = { x: 1 }; return [!delete o?.x, o]; });
show("this", () => { const o: any = { x: 1, drop() { return delete this?.x; } }; return [o.drop(), "x" in o]; });
class Base { get inner() { return holder; } }
const holder: any = { x: 1, y: 2 };
class Derived extends Base { drop() { return delete (super.inner as any)?.x; } }
show("super", () => [new Derived().drop(), holder]);
show("environment", () => {
  process.env.PERRY_CASE_KEY = "1";
  return [delete process.env?.PERRY_CASE_KEY, "PERRY_CASE_KEY" in process.env];
});
show("a plain chain", () => { const o: any = { x: { y: 1 } }; return [o?.x.y, delete o.x.y, o?.x.y, o]; });

async function suspended() {
  const o: any = { x: 1, y: 2 };
  const key = async () => "x";
  console.log("awaited key", delete o?.[await key()], JSON.stringify(o));
  console.log("awaited head", delete (await (async () => o)())?.y, JSON.stringify(o));
  console.log("awaited and stopped", delete none?.[await key()]);
}
function* generated(): any {
  const o: any = { x: 1, y: 2 };
  console.log("yielded key", delete o?.[yield 1], JSON.stringify(o));
}
const steps = generated();
steps.next();
steps.next("y");
suspended();
export {};
