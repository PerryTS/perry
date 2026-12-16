function f(x: any = 0, y?: any, z?: any) {
    console.log(arguments.length, x, y, z);
}
f.call(null, 1, 2);
f.apply(null, {0: 3, 1: 4, length: 2});
f.apply(null, null);
Reflect.apply(f, null, [5, 6]);
const b = f.bind(null, 7).bind(null, 8);
setImmediate(b, 9);
const a: any[] = [10, 11];
setImmediate(f, 9, ...a);
setImmediate(f, ...a, 12);
function other(x: any) { console.log("second", arguments.length, x); }
for (const cb of [f, other]) setImmediate(cb, 13);
class Parent {
    constructor(x: number, y: number) { console.log(arguments.length, x, y); }
}
class Child extends Parent { constructor(x: number) { super(x, 17); } }
new Child(16);
const Bound: any = Parent.bind(null, 18);
new Bound(19);
Reflect.construct(Bound, [20]);
