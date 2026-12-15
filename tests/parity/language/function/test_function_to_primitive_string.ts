// ToString(function) is ToPrimitive(f, string): a `Symbol.toPrimitive` method
// of the function answers before Function.prototype.toString.
function G() { return 1; }
(G as any)[Symbol.toPrimitive] = (hint: string) => "G!" + hint;
console.log(`${G}`);
console.log(String(G));
console.log((G as any) + "");
console.log(`${(G as any)}` === "G!string", [G].join());
const arrow: any = () => 0;
arrow[Symbol.toPrimitive] = function (this: any, hint: string) { return hint === "number" ? 42 : "arrow:" + hint; };
console.log(`${arrow}`, String(arrow), +arrow, arrow + "");
const n: any = function () {};
n[Symbol.toPrimitive] = () => 5;
console.log(`${n}`, String(n) === "5");
const bad: any = function () {};
bad[Symbol.toPrimitive] = () => ({});
try { console.log(`${bad}`); } catch (e: any) { console.log(e instanceof TypeError); }
class C { static [Symbol.toPrimitive](hint: string) { return "C:" + hint; } }
console.log(`${C}`, String(C), (C as any) + "");
const o: any = { [Symbol.toPrimitive]: (h: string) => "o:" + h };
console.log(`${o}`, String(o), o + "");
function plain() { return 2; }
console.log(`${plain}` === plain.toString());
