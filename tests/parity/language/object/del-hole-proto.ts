// R-DEL-HOLE: a deleted key uncovers the prototype chain (a value, a
// setter); a re-add shadows it again.
let setHits = 0;
const proto: any = { a: "pa", get g() { return "pg"; }, set s(v: number) { setHits += v; } };
function ra(o: any) { return o.a; } function rb(o: any) { return o.b; } function rg(o: any) { return o.g; }
const lit: any = { __proto__: proto, a: 1, b: 2, g: 3, s: 4 };
const made: any = Object.create(proto); made.a = 1; made.b = 2;
const linked: any = { a: 1, b: 2, g: 3 }; Object.setPrototypeOf(linked, proto);
const plain: any = { a: 1, b: 2, toString: 5 };
for (const o of [lit, made, linked]) {
  console.log(ra(o), rb(o), rg(o));
  delete o.a; delete o.g; delete o.s;
  console.log(ra(o), rb(o), rg(o), Object.keys(o).join(","));
  o.s = 7; o.a = 9;
  console.log(ra(o), rb(o), rg(o), Object.keys(o).join(","), setHits);
}
delete plain.toString; delete plain.a;
console.log(typeof plain.toString, ra(plain), rb(plain), String(plain));
