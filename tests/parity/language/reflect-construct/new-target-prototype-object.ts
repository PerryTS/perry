// `Object.prototype` as the prototype of a builtin object: none of the
// builtin's own methods is there.
function F(this: any) {}
F.prototype = Object.prototype;
const m: any = Reflect.construct(Map, [], F as any);
console.log(typeof m.get, m.hasOwnProperty("x"));
try { m.get("a"); console.log("no error"); } catch (e: any) { console.log(e.name); }
const a: any = Reflect.construct(Array, [1, 2], F as any);
console.log(typeof a.push, a.length, Array.isArray(a));
try { a.push(1); console.log("no error"); } catch (e: any) { console.log(e.name); }
export {};
