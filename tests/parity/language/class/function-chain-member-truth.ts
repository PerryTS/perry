// What a class or function reads off its prototype chain keeps its kind in a truth test.
{
function f() {} class K {} class L extends Map {}
const a: any = (f as any)[Symbol.hasInstance]; console.log(a ? "yes" : "no", typeof a);
}
{
class K {}
const a: any = (K as any)[Symbol.hasInstance]; console.log(a ? "yes" : "no", typeof a);
}
{
class K { static bump() { return 1; } }
const v: any = (K as any).call;
console.log(v ? "truthy" : "falsy", typeof v);
}
