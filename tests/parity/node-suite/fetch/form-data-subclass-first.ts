// A `class F extends FormData` instance has FormData's methods even when it
// is the first FormData the program constructs (#17159).
class F extends FormData {}
const f: any = new F();
try {
  f.append("a", "b");
  console.log("first subclass", f.get("a"), f.has("a"), [...f.keys()].join());
} catch (e: any) {
  console.log("first subclass THREW", e.message);
}
console.log("instanceof", f instanceof F, f instanceof FormData);
new FormData();
console.log("after a plain FormData", typeof (new F() as any).append);
