// The `Function` constructor inherits from `%Function.prototype%` (ECMA-262
// 20.2.2), as every other function does: a member that it does not own is read
// there, never on the global object.
const F: any = Function, proto: any = Function.prototype;
console.log("own            :", Reflect.ownKeys(F).map(String).sort().join());
console.log("[[Prototype]]  :", Object.getPrototypeOf(F) === proto);
console.log("call/apply/bind:", (Function as any).call === proto.call, (Function as any).apply === proto.apply, (Function as any).bind === proto.bind);
console.log("toString       :", (Function as any).toString === proto.toString);
console.log("hasInstance    :", (Function as any)[Symbol.hasInstance] === proto[Symbol.hasInstance]);

(globalThis as any).indicator = 1;
(Object as any).indicator = 2;
console.log("no such member :", (Function as any).indicator, "indicator" in F);

function userFn() {}
const arrow = () => {};
for (const f of [userFn, arrow, userFn.bind(null), class {}] as any[]) console.log("a function     :", f.call === F.call, f.indicator);

console.log("name, length   :", Function.name, Function.length);
(Function as any).indicator = 42;
console.log("own member     :", (Function as any).indicator, (userFn as any).indicator, Object.keys(F).join());
delete (Function as any).indicator;
console.log("after delete   :", (Function as any).indicator);
