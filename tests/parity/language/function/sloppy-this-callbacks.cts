// A callback without a thisArg, Reflect.apply, bind and tagged templates pass `undefined`
// (ECMA-262 23.1.3.21, 28.1.1, 10.4.1.1, 13.3.11), which a sloppy function binds as the global object.
function cb(this: any, x: any) { return String(this.val) + x; }
console.log([1, 2].map(cb).join(), [1, 2].map(cb, { val: 7 }).join());
const seen: string[] = [];
function each(this: any) { seen.push(String(this.val)); }
[1].forEach(each); [1].forEach(each, { val: 3 }); console.log(seen.join());
function cmp(this: any, a: any, b: any) { seen.push(String(this.w)); return a - b; }
[2, 1].sort(cmp); cmp.call({ w: 1 }, 1, 2); console.log(seen.join());
function get(this: any) { return String(this.g); }
console.log(Reflect.apply(get, undefined, []), Reflect.apply(get, { g: 1 }, []), get.bind(null)(), get.bind({ g: 2 })());
function outer(this: any) { const h = () => String(this.h); return h(); }
console.log((outer as any)(), outer.call({ h: 1 }));
function* gen(this: any) { yield String(this.y); yield String(this.y); }
console.log([...gen.call(undefined)].join(), [...gen.call({ y: 1 })].join());
async function later(this: any) { await 0; return String(this.z); }
later.call({ z: 1 }).then((a) => later.call(undefined).then((b) => console.log(a, b)));
