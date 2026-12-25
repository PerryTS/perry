// 15.7.14 ClassDefinitionEvaluation: computed names, then static fields and
// blocks, once, where the class expression is evaluated.
const log: any[] = [];
let n: any = 0;
function t(x: any): any {
  log.push(x + ":" + n++);
  return x;
}
class P {}

const A: any = class {
  static v: any = t("A.v");
  static {
    t("A.block");
  }
  [t("A.field")]: any = 1;
  [t("A.method")](): any {}
  static [t("A.key")]: any = t("A.value");
};
console.log(Object.keys(A).join());
const B: any = n < 0 ? class { static v: any = t("not taken"); static [t("no")]: any = 1; } : null;
const C: any = [class { static [t("C.key")]: any = t("C.value"); }];
let D: any = null;
D ??= class extends P { static #p: any = t("D.p"); static get(): any { return this.#p; } };
console.log(B, Object.keys(C[0]).join(), D.get());
try {
  D = class { static a: any = t("E.a"); static { throw new Error("stop"); } static b: any = t("no"); };
} catch (e: any) {
  console.log(e.message, D.get());
}
export default class { static v: any = t("default"); }

function mixin(Q: any): any {
  return class extends Q { static s: any = t("mixin.s"); static { t("mixin.block"); } };
}
const M1: any = mixin(P);
const M2: any = mixin(P);
console.log(M1.s, M2.s, M1 === M2, M1.name === "");
function reads(Q: any): any {
  return class extends Q { static s: any = Q.name; };
}
const R: any = reads(P);
console.log(R.s);
console.log(log.join(" "));
setTimeout(() => console.log(n, log.length), 1);
