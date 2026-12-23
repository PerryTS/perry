// A static of a builtin constructor replaced by the program: the call runs the replacement (10.1.9.2, 10.1.8.1).
const A: any = Array;
const O: any = Object;
console.log(A.of(1, 2).length, O.keys({ a: 1 }).length);
A.of = function (a: any, b: any) { return "of " + a + b; };
console.log(A.of(1, 2));
Object.defineProperty(O, "keys", { value: (o: any) => "keys " + typeof o });
console.log(O.keys({ a: 1 }));
