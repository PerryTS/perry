// Accessors of built-in prototypes (DEC 250). One that reads take from the
// prototype is the program's to redefine and delete, as in node; one that every
// read answers by name is refused instead of dropped.
const mine: any = "mine";
function attempt(label: string, f: () => void) {
  try { f(); console.log(label + ": ok"); } catch (e: any) { console.log(label + ": " + e.name + ": " + e.message); }
}
const show = (v: any): string => v === mine ? "mine" : v === undefined ? "undefined" : typeof v;
function probe(name: string, P: any, key: string, make: () => any) {
  const before = make();
  const saved = Object.getOwnPropertyDescriptor(P, key)!;
  attempt("define get " + name + "." + key, () => Object.defineProperty(P, key, { get() { return mine; }, configurable: true }));
  const got = [before[key], make()[key], Object.create(before)[key]];
  attempt("define value " + name + "." + key, () => Object.defineProperty(P, key, { value: mine, configurable: true }));
  got.push(before[key], make()[key]);
  attempt("delete " + name + "." + key, () => { delete P[key]; });
  got.push(before[key]);
  attempt("restore " + name + "." + key, () => Object.defineProperty(P, key, saved));
  got.push(before[key]);
  console.log("  " + got.map(show).join(" "));
}
const TA = Object.getPrototypeOf(Uint8Array.prototype);
probe("TypedArray.prototype", TA, "byteOffset", () => new Uint8Array(4));
probe("TypedArray.prototype", TA, "byteLength", () => new Float64Array(4));
probe("TypedArray.prototype", TA, "length", () => new Int16Array(4));
probe("Crypto.prototype", Crypto.prototype, "subtle", () => crypto);
probe("URLSearchParams.prototype", URLSearchParams.prototype, "size", () => new URLSearchParams("a=1"));
// Direct spellings.
Object.defineProperty(TA, "byteOffset", { get() { return mine; }, configurable: true });
Object.defineProperty(Crypto.prototype, "subtle", { get() { return mine; }, configurable: true });
Object.defineProperty(URLSearchParams.prototype, "size", { get() { return mine; }, configurable: true });
const bytes = new Uint8Array(4), query = new URLSearchParams("a=1");
console.log(show(bytes.byteOffset), show(crypto.subtle), show(query.size));
// Every read answers these by name: refused.
const refused: [string, any, string][] = [
  ["Request", Request.prototype, "url"], ["Response", Response.prototype, "status"],
  ["WritableStream", WritableStream.prototype, "locked"],
];
for (const [name, P, key] of refused) {
  attempt("define " + name + "." + key, () => Object.defineProperty(P, key, { get() { return mine; }, configurable: true }));
}
