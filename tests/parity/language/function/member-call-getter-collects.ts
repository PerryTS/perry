// A member call whose getter allocates enough to collect: the receiver and the
// arguments of the call are read after the getter ran.
let junk: unknown[] = [];
function churn(): void {
  junk = [];
  for (let i = 0; i < 3000; i++) junk.push({ i, s: "x" + i, a: [i] });
}
const sym = Symbol("s");
class T {
  tag: string;
  constructor(n: number) { this.tag = "t" + n; }
  get 3() { churn(); return function (this: any, a: any) { return this.tag + ":" + a; }; }
  get 7() { churn(); return undefined; }
  get named() { churn(); return function (this: any, a: any) { return this.tag + ":" + a; }; }
  get [sym]() { churn(); return function (this: any, a: any) { return this.tag + ":" + a; }; }
}
function byIndex(o: any, i: number, s: string) { return o[i](s); }
function byName(o: any, s: string) { return o.named(s); }
function byKey(o: any, k: any, s: string) { return o[k](s); }
function bySpread(o: any, k: any, a: string[]) { return o[k](...a); }
function noArgs(o: any, i: any) { return o[i](); }
const wrong = { index: 0, name: 0, key: 0, symbol: 0, spread: 0 };
let thrown = 0;
for (let n = 0; n < 800; n++) {
  const s = "a long enough heap string " + n;
  const want = "t" + n + ":" + s;
  if (byIndex(new T(n), 3, s) !== want) wrong.index++;
  if (byName(new T(n), s) !== want) wrong.name++;
  if (byKey(new T(n), "na" + (n < 0 ? "" : "med"), s) !== want) wrong.key++;
  if (byKey(new T(n), sym, s) !== want) wrong.symbol++;
  if (bySpread(new T(n), n % 2 ? 3 : sym, [s]) !== want) wrong.spread++;
  try { noArgs(new T(n), 7); } catch (e) { if (e instanceof TypeError) thrown++; }
}
console.log(JSON.stringify(wrong), thrown);
