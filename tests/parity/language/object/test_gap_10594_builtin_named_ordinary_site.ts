// #10594: a method named like a Date, Number or Array builtin on a receiver of
// another kind is an ordinary method call. Every receiver reaches the same call
// site through one untyped parameter, so the site sees each kind in turn.
const log: string[] = [];
const say = (name: string, f: () => any) => {
  let r: any;
  try { r = f(); } catch (e: any) { r = e.constructor.name; }
  log.push(`${name}: ${typeof r === "string" ? r : String(r)}`);
};
function getTime(r: any) { return r.getTime(); }
function toISOString(r: any) { return r.toISOString(); }
function setHours(r: any, a: any, b: any) { return r.setHours(a, b); }
function toFixed(r: any, d: any) { return r.toFixed(d); }
function toLocale(r: any) { return r.toLocaleString(); }
function toSorted(r: any, f: any) { return r.toSorted(f); }
function toSpliced(r: any, a: any) { return r.toSpliced(a); }

function Day(this: any, t: number) { this.t = t; }
Day.prototype.getTime = function (this: any) { return this.t; };
Day.prototype.toISOString = function (this: any) { return "iso" + this.t; };
Day.prototype.setHours = function (this: any, a: any, b: any) { this.t = a + b; return arguments.length + ":" + this.t; };
Day.prototype.toFixed = function (this: any, d: any) { return this.t + "/" + d; };
Day.prototype.toLocaleString = function (this: any) { return "loc" + this.t; };
Day.prototype.toSorted = function (this: any, f: any) { return "sorted" + this.t + typeof f; };
Day.prototype.toSpliced = function (this: any, a: any) { return "spliced" + this.t + a; };
const D: any = Day;

const trace: string[] = [];
const receivers: [string, any][] = [
  ["fn-ctor", new D(3)],
  ["date", new Date(86400000)],
  ["number", 2.345],
  ["array", [3, 1, 2]],
  ["string", "s"],
  ["object.create", Object.create(new D(5))],
  ["own", { getTime: () => "own", toISOString() { return "own"; }, setHours: (a: any) => a, toFixed: (d: any) => d, toLocaleString: () => "own", toSorted: () => "own", toSpliced: () => "own" }],
  ["getter", Object.create(null, { getTime: { get() { trace.push("get"); return function (this: any) { return "via getter " + (this !== undefined); }; } } })],
  ["proxy", new Proxy(new D(7), { get(t, k, r) { trace.push("trap " + String(k)); return Reflect.get(t, k, r); } })],
  ["date proto child", Object.create(Date.prototype)],
  ["no method", {}],
  ["not callable", { getTime: 1, toISOString: 1, setHours: 1, toFixed: 1, toLocaleString: 1, toSorted: 1, toSpliced: 1 }],
  ["null", null],
  ["undefined", undefined],
  ["symbol", Symbol("q")],
  ["map", new Map()],
  ["typed", new Uint8Array([9, 4, 6])],
];
const dateOwn: any = new Date(5); dateOwn.getTime = () => "date own"; dateOwn.toISOString = function () { return "date own " + this.valueOf(); };
receivers.push(["date own", dateOwn]);
const arrOwn: any = [2, 1]; arrOwn.toSorted = () => "array own";
receivers.push(["array own", arrOwn]);
for (let round = 0; round < 2; round++) {
  for (const [name, r] of receivers) {
    say(name + " getTime", () => getTime(r));
    say(name + " toISOString", () => toISOString(r));
    if (name !== "date") say(name + " setHours", () => setHours(r, 1, 2));
    say(name + " toFixed", () => toFixed(r, 1));
    if (name !== "date" && name !== "date own") say(name + " toLocaleString", () => toLocale(r));
    say(name + " toSorted", () => toSorted(r, undefined));
    say(name + " toSpliced", () => toSpliced(r, 1));
  }
}
log.push(trace.join());

// The method is read again on every call: a replaced, deleted or shadowed one.
const day = new D(11);
const seen: any[] = [];
for (let i = 0; i < 6; i++) {
  if (i === 2) Day.prototype.getTime = function (this: any) { return -this.t; };
  if (i === 3) day.getTime = () => "shadow";
  if (i === 4) delete day.getTime;
  if (i === 5) Object.setPrototypeOf(day, { getTime() { return "new proto"; } });
  seen.push(getTime(day));
}
log.push(seen.join());
class Stamp extends Date { getTime() { return super.getTime() + 1; } }
say("subclass", () => getTime(new Stamp(10)) + "," + toISOString(new Stamp(10)));
// Live across collections: the receiver and the arguments stay rooted.
let sum = 0;
for (let i = 0; i < 60000; i++) {
  const d = new D(i);
  sum += setHours(d, { valueOf: () => i } as any, 1).length + getTime(new D([i][0])) + toISOString(d).length;
}
log.push(String(sum));
console.log(log.join("\n"));
