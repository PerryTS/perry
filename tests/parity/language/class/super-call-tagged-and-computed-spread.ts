// Every call of a SuperProperty runs with the current `this` and its whole
// argument list: tagged templates and computed keys with a spread
// (ECMA-262 13.3.7.1, 13.3.11.1).
class P {
  tag: any = "P";
  static tag: any = "SP";
  m(...v: any[]) {
    return `m ${this.tag} ${v.length} ${v.map(String).join("|")}`;
  }
  static m(...v: any[]) {
    return `sm ${this.tag} ${v.length} ${v.map(String).join("|")}`;
  }
  get g(): any {
    return function (this: any, ...v: any[]) {
      return `g ${this.tag} ${v.length}`;
    };
  }
}
const key = ["m"].join("");
const xs: any[] = [1, "b"];
class A extends P {
  tag: any = "A";
  static tag: any = "SA";
  field: any = (super[key as "m"] as any)(...xs);
  arrow: any = () => (super[key as "m"] as any)(0, ...xs, 9);
  tagged(v: any) {
    return (super.m as any)`x${v}y`;
  }
  taggedKey(v: any) {
    return (super[key as "m"] as any)`x${v}y`;
  }
  taggedGetter() {
    return super.g`x`;
  }
  computed(...v: any[]) {
    return (super[key as "m"] as any)(...v);
  }
  static computed(...v: any[]) {
    return (super[key as "m"] as any)(...v);
  }
  static tagged(v: any) {
    return (super.m as any)`x${v}`;
  }
}
const a = new A();
console.log(a.field);
console.log(a.arrow());
console.log(a.tagged(1));
console.log(a.taggedKey(2));
console.log(a.taggedGetter());
console.log(a.computed(...xs));
console.log(a.computed());
console.log(A.computed(...xs, ...xs));
console.log(A.tagged(3));
const o: any = {
  __proto__: { m: P.prototype.m },
  tag: "o",
  tagged(v: any) {
    return (super.m as any)`x${v}`;
  },
  computed(...v: any[]) {
    return (super[key as never] as any)(...v);
  },
};
console.log(o.tagged(4));
console.log(o.computed(...xs));
export {};
