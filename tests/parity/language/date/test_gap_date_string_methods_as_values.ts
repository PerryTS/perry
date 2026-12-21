// Date.prototype.toDateString / toTimeString reached as values: they run their
// own body on `this`, never a method of that name on the receiver.
const at = new Date(2024, 0, 15, 12, 30, 45);

console.log(Date.prototype.toDateString.call(at));
console.log(Date.prototype.toTimeString.call(at).slice(0, 8));
console.log(Reflect.apply(Date.prototype.toDateString, new Date(0), []).length > 0);

const name: any = ["toDate", "String"].join("");
console.log((at as any)[name]());
const time = at.toTimeString;
console.log(time.call(at).startsWith("12:30:45 GMT"));
console.log(Date.prototype.toDateString.call(new Date(NaN)), Date.prototype.toTimeString.call(new Date(NaN)));

function errorOf(run: () => unknown): string {
  try {
    return "returned " + String(run());
  } catch (e: any) {
    return e.name;
  }
}
for (const bad of [{}, 1, undefined, null, "x", Date.prototype, { toDateString() { return "user code ran"; }, toTimeString() { return "user code ran"; } }] as any[]) {
  console.log(errorOf(() => Date.prototype.toDateString.call(bad)), errorOf(() => Date.prototype.toTimeString.call(bad)));
}

class Stamp extends Date {}
const stamp = new Stamp(2024, 0, 15);
console.log(Date.prototype.toDateString.call(stamp), stamp.toDateString());

console.log(Date.prototype.toDateString.name, Date.prototype.toDateString.length, Date.prototype.toTimeString.name, Date.prototype.toTimeString.length);
Object.defineProperty(Date.prototype.toDateString, "name", { value: "getTime" });
console.log(Date.prototype.toDateString.call(at));
console.log(Object.getOwnPropertyNames(Date.prototype).sort().join());
