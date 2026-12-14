// Creating a function's `prototype` or a built-in family defines its own
// `constructor` (10.2.5 MakeConstructor): an accessor the program puts on
// Object.prototype under that name is not called, by the first use of a
// function's prototype, of a built-in, or of console.log.
const calls: string[] = [];
const label = (v: any): string => (typeof v === "function" ? "function " + v.name : String(v));
Object.defineProperty(Object.prototype, "constructor", {
  configurable: true,
  get() { return "inherited"; },
  set(this: any, v: any) { calls.push(label(v)); },
});
const own = (o: any): string => {
  const d: any = Object.getOwnPropertyDescriptor(o, "constructor");
  return d ? [label(d.value), d.writable, d.enumerable, d.configurable].join() : "none";
};
console.log("first log", { a: 1 }, [1], new Map([[1, 2]]), calls.join());
function F(this: any) { this.x = 1; }
console.log("function", own((F as any).prototype), new (F as any)().constructor === F, calls.join());
const expr: any = (() => function () { /* empty */ })();
console.log("expression", own(expr.prototype), new expr().constructor === expr, calls.join());
class K { m() { return 1; } }
console.log("class", own(K.prototype), new K().constructor === K, calls.join());
const made: any[] = [];
for (let i = 0; i < 50; i++) made.push(function () { return i; });
console.log("many", made.every((f) => f.prototype.constructor === f && Object.keys(f.prototype).length === 0), calls.join());
console.log("buffer", own(Buffer.prototype), Object.keys(Buffer.prototype).includes("constructor"), calls.join());
const I: any = Intl;
for (const name of ["NumberFormat", "DateTimeFormat", "Collator", "PluralRules", "Locale", "Segmenter", "ListFormat"]) {
  console.log(name, own(I[name].prototype), calls.join());
}
console.log(new Intl.NumberFormat("en-US").format(1234.5), new Intl.Locale("en-US").toString(), calls.join());
console.log("stream", new TextEncoderStream().constructor === TextEncoderStream, calls.join());
const user: any = {};
user.constructor = 7;
console.log("user write", user.constructor, Object.keys(user).length, calls.join());
