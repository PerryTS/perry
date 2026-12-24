// Promise.all and its kin called on another constructor run that constructor's
// `resolve` for each item and call `then` on what it returns.
let seen: any;
let box: any = null;
class C {
  constructor(executor: any) {
    executor((v: any) => console.log("resolved", v === undefined ? "undefined" : JSON.stringify(v)), () => {});
  }
  static resolve(v: any) {
    seen = v;
    box = { v };
    return { then: (f: any) => f(v.id) };
  }
}
for (const name of ["all", "allSettled", "race", "any"]) {
  seen = undefined;
  box = null;
  (Promise as any)[name].call(C, [{ id: name }]);
  console.log(name, seen ? seen.id : "none", box ? "box" : "no box");
}
function Plain(this: any, executor: any) {
  executor(() => {}, () => {});
}
let last: any;
(Plain as any).resolve = (v: any) => {
  last = v;
  return v;
};
Promise.all.call(Plain as any, [{ then() {}, id: 7 }]);
console.log("function", last ? last.id : "none");
class Sub extends Promise<any> {
  static kept: any;
  static resolve(v: any): any {
    Sub.kept = { v };
    return super.resolve(v);
  }
}
Sub.allSettled([1]).then((r: any) => console.log("subclass", r[0].value, Sub.kept ? Sub.kept.v : "none"));
