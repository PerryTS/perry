// `instanceof` follows the prototype an object was made with. The new targets
// are used after the tests below have already seen ordinary objects.
class Other { mark = "other"; }
class E2 extends Error { k = 1; }

function dates(v: any): string {
  if (v instanceof Date) return "date";
  return "no date " + v.mark;
}
function errors(v: any): string {
  if (v instanceof Error) return "error";
  return "no error " + v.mark;
}
function pick(v: any): any {
  if (!(v instanceof Date)) return v;
  return "in the date arm";
}

console.log(dates(new Date(0)), dates(new Other()));
console.log(errors(new Error("x")), errors(new Other()));

function F(this: any) {}
F.prototype = { mark: "given" };
const d: any = Reflect.construct(Date, [0], F as any);
const e: any = Reflect.construct(Error, ["m"], F as any);
const back = pick(d);
console.log(back === d, back.mark, pick(new Date(1)));
console.log(dates(d), errors(e));

// A prototype that leads back to the builtin one keeps the answer.
function K(this: any) {}
K.prototype = Object.create(Date.prototype);
console.log(dates(Reflect.construct(Date, [0], K as any)));

const viaProxy: any = Reflect.construct(E2, ["m"], new Proxy(function () {} as any, {
  get(t: any, k: any) { return k === "prototype" ? F.prototype : t[k]; },
}));
console.log(errors(new E2("x")), errors(viaProxy));
export {};
