// The method of a call is read before its arguments run (ECMA-262 13.3.6.1): an
// argument that replaces it does not change which function this call runs.
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
const show = (n: string, f: () => any) => {
  try {
    const v = f();
    console.log(n, ArrayBuffer.isView(v) ? "view " + Array.from(v as any).join() : typeof v + " " + String(v));
  } catch (e: any) { console.log(n, "throws", e.name); }
};
let undo = () => {};
const swap = (o: any, k: string, r: any) => {
  const old = Object.getOwnPropertyDescriptor(o, k);
  Object.defineProperty(o, k, { value: () => "late", configurable: true, writable: true });
  undo = () => { if (old) Object.defineProperty(o, k, old); else delete o[k]; };
  return r;
};
const kinds: [string, () => any, any][] = [
  ["u8", () => new Uint8Array([3, 1, 2]), Uint8Array.prototype],
  ["f64", () => new Float64Array([3, 1, 2]), Float64Array.prototype],
  ["buffer", () => Buffer.from([3, 1, 2]), Uint8Array.prototype],
];
for (const [name, make, KP] of kinds) {
  const u: any = make();
  for (const [where, P] of [["shared", TA], ["kind", KP]] as [string, any][]) {
    const t = name + " " + where;
    show(t + " fill", () => make().fill(swap(P, "fill", 1), 1)); undo();
    show(t + " set", () => u.set(swap(P, "set", [7]))); undo();
    show(t + " copyWithin", () => make()["copyWithin" as string](...[0, swap(P, "copyWithin", 1)])); undo();
    show(t + " join", () => u.join(swap(P, "join", "-"))); undo();
    show(t + " map", () => u.map(swap(P, "map", (x: number) => x + 1))); undo();
    const k = ["a", "t"].join("");
    show(t + " computed", () => u[k](swap(P, "at", 1))); undo();
    show(t + " spread", () => u.at(...swap(P, "at", [1]))); undo();
    show(t + " computed spread", () => u[k](...swap(P, "at", [1]))); undo();
    show(t + " after", () => u.at(1));
  }
  if (name !== "buffer") {
    show(name + " fill", () => make().fill(swap(TA, "fill", 1))); undo();
    show(name + " subarray", () => u.subarray(swap(TA, "subarray", 1))); undo();
    show(name + " slice", () => u.slice(...swap(KP, "slice", [1]))); undo();
    show(name + " own", () => { const v = make(); return v.fill((v.fill = () => "late", 1), 1); });
  }
}
