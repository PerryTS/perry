// Object.setPrototypeOf(fn, Reflect): fn.apply is Reflect.apply (10.1.8.1), an intrinsic, but not Function.prototype's.
function add(a: number, b: number) { return a + b; }
function host() { return "host"; }
Object.setPrototypeOf(host, Reflect);
const h: any = host;
try { console.log(h.apply(add, null, [1, 2])); } catch (e: any) { console.log(e.constructor.name); }
console.log(typeof h.call);
class K { static x = 1; }
Object.setPrototypeOf(K, Reflect);
try { console.log((K as any).apply(add, null, [3, 4])); } catch (e: any) { console.log(e.constructor.name); }
