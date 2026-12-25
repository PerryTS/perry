// A type assertion or parentheses around the callee keep its receiver:
// `(o.m as F)?.(x)` calls `m` with `this` = `o` (ECMA-262 13.2.9.2, 13.3.9.1).
class P {
  tag: any = "P";
  m(...v: any[]) {
    return `m ${this.tag} ${v.join("|")}`;
  }
}
class A extends P {
  tag: any = "A";
  one(v: any) {
    return (super.m as any)?.(v);
  }
  spread(...v: any[]) {
    return (super.m as any)?.(...v);
  }
  missing() {
    return ((super.m as any).nothing as any)?.(1);
  }
  own(v: any) {
    return (this.m as any)?.(v);
  }
}
const xs: any[] = [1, 2];
const a: any = new A();
console.log(a.one(1));
console.log(a.spread(...xs));
console.log(a.missing());
console.log(a.own(2));
console.log((a.m as any)?.(3));
console.log((a.m as any)?.(...xs));
console.log((a["m"] as any)?.(4));
console.log(a.m!?.(5));
console.log((a.none as any)?.(6));
console.log((a?.m as any)?.(7));
let nothing: any;
console.log((nothing?.m as any)?.(8));
let reads = 0;
const once: any = {
  tag: "once",
  get m() {
    reads++;
    return function (this: any, v: any) {
      return `${this.tag} ${v}`;
    };
  },
};
console.log((once.m as any)?.(9), reads);
export {};
