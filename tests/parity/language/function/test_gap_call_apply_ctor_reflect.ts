// TypeError's [[Prototype]] is Error: an own Error.apply is TypeError.apply (10.1.8.1).
function add(a: any, b: any) { return a + b; }
const T: any = TypeError;
const E: any = Error;
console.log(T.apply(null, ["m"]).message);
E.apply = Reflect.apply;
console.log(T.apply(add, null, [1, 2]));
console.log(E.apply(add, null, [3, 4]));
