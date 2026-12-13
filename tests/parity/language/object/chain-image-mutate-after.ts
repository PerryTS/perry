// CHAINIMG: builtin prototypes written after the program has used them;
// reads that already ran through the chain must see the new keys.
function readAll(x: any): string {
  return [x.alate, x.mlate, x.elate, x.tlate, typeof x.toString].join("|");
}
const a: any = [5, 6, 7];
const m: any = new Map([["k", 1]]);
const s: any = new Set([1]);
const e: any = new RangeError("r");
const u: any = new Int32Array([1, 2]);
console.log(readAll(a), readAll(m), readAll(e), readAll(u));
console.log(a.map((x: number) => x * 2).join(","), m.get("k"), s.has(1), e.message, u.join(","));

(Array.prototype as any).alate = "A";
(Map.prototype as any).mlate = "M";
(Error.prototype as any).elate = "E";
(Object.getPrototypeOf(Int32Array.prototype) as any).tlate = "T";
console.log(readAll(a), readAll(m), readAll(e), readAll(u));
console.log("elate" in new SyntaxError("x"), "tlate" in new Uint16Array(1), "mlate" in s);

// Shadow a builtin method below the prototype (a subclass and an own
// member), then remove the shadow.
class MyMap extends Map<string, number> {
  get(k: string) { return 100 + (super.get(k) ?? 0); }
}
const mm = new MyMap([["k", 2]]);
console.log(mm.get("k"), (mm as any).mlate);
const own: any = new Set([3]);
own.has = () => "own-has";
console.log(own.has(3));
delete own.has;
console.log(own.has(3));

// An added accessor on an intermediate builtin prototype.
Object.defineProperty(Error.prototype, "tag", {
  get() { return "tag:" + this.name; },
  configurable: true,
});
console.log(e.tag, new TypeError("t").tag, (new EvalError("v") as any).tag);

delete (Array.prototype as any).alate;
delete (Map.prototype as any).mlate;
delete (Error.prototype as any).elate;
delete (Error.prototype as any).tag;
delete (Object.getPrototypeOf(Int32Array.prototype) as any).tlate;
console.log(readAll(a), readAll(m), readAll(e), readAll(u), e.tag);
const keys: string[] = [];
for (const k in m) keys.push(k);
console.log(keys.join(","), a.join(","));
