// The replacement goes through a namespace handed on as a value. A call with a closure among its arguments, and
// `typeof`, both see the live member.
const c: any = JSON.parse("{}");
const r: any = c.a ? c : Math;
console.log("before", typeof Math.max, Math.max(...[1, 2].map((x) => x)));
r.max = (...a: any[]) => "MINE " + typeof a[0];
console.log("function", typeof Math.max, Math.max((() => 1) as any, 2));
r.max = 7;
console.log("number", typeof Math.max, typeof Math.max === "function");
try { Math.max((() => 1) as any, 2); } catch (e) { console.log((e as any).constructor.name); }
const j: any = c.a ? c : JSON;
j.stringify = (v: any, f: any) => f(v);
console.log("JSON", typeof JSON.stringify, JSON.stringify(3, ((v: any) => v + 1) as any));
delete j.stringify;
console.log("deleted", typeof JSON.stringify);
