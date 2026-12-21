// The base64/hex methods of Uint8Array read their options after the call
// starts. A getter that allocates there must not cost the call its receiver
// or its other arguments.
let sink: any[] = [];
function churn(): void {
  for (let r = 0; r < 40; r++) {
    sink = [];
    for (let i = 0; i < 2000; i++) sink.push({ i, s: "x" + i });
  }
}
function opts(alphabet: string, padding: boolean): any {
  return {
    get alphabet() { churn(); return alphabet; },
    get omitPadding() { churn(); return padding; },
    get lastChunkHandling() { churn(); return "loose"; },
  };
}
const P: any = Uint8Array.prototype;
function text(n: number): string { return ["AQID", "BPv/", String(n)].slice(0, 2).join(""); }

const make = (): any => new Uint8Array([1, 2, 3, 250, 251, 255, 7]);
console.log("named", make().toBase64(opts("base64url", true)));
console.log("call", P.toBase64.call(make(), opts("base64", false)));
const enc = P.toBase64;
console.log("value", Reflect.apply(enc, make(), [opts("base64url", false)]));
console.log("hex", make().toHex(), P.toHex.call(make()));

const named: any = new Uint8Array(6);
const r1 = named.setFromBase64(text(1), opts("base64", false));
console.log("setFromBase64", r1.read, r1.written, Array.from(named).join());
const called: any = new Uint8Array(6);
const r2 = P.setFromBase64.call(called, text(2), opts("base64", false));
console.log("setFromBase64 call", r2.read, r2.written, Array.from(called).join());
const hex: any = new Uint8Array(3);
const r3 = P.setFromHex.call(hex, ["0a", "ff", "10"].join(""));
console.log("setFromHex", r3.read, r3.written, Array.from(hex).join());
for (const [name, f] of [
  ["not a view", () => P.toBase64.call({}, opts("base64", false))],
  ["wrong kind", () => P.toHex.call(new Uint16Array(2))],
] as any) {
  try { f(); console.log(name, "no error"); } catch (e: any) { console.log(name, e.name); }
}
