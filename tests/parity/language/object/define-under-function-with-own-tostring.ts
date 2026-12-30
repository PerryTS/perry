// A reject function that owns %Object.prototype.toString% converts to
// "[object Function]" (ECMA-262 20.1.3.6), not to its NativeFunction text: a
// define under it creates that name (7.1.19 ToPropertyKey).
class Holder { constructor() { (this as any)["[object Function]"] = 1; } }
const changes: any[] = [
  (f: any) => { f.toString = Object.prototype.toString; },
  (f: any) => { Object.defineProperty(f, "toString", { get: () => Object.prototype.toString }); },
];
for (const change of changes) {
  const target: any = new Holder();
  new Promise((_resolve: any, reject: any) => {
    change(reject);
    Object.defineProperty(target, reject, { value: "stored" });
    console.log(typeof target["[object Function]"], target["[object Function]"]);
  });
}
const alone: any = new Holder();
new Promise((_resolve: any, reject: any) => {
  reject.toString = Object.prototype.toString;
  Object.defineProperty(alone, reject, { value: "alone" });
  const result = alone["[object Function]"];
  console.log(typeof result === "string" ? result : "missing");
});
