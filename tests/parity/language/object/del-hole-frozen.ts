// R-DEL-HOLE: a delete on a frozen or sealed object and of a
// non-configurable key changes nothing.
function mk(i: number): any { return { a: i, b: i + 1, c: i + 2 }; }
function ra(o: any) { return o.a; } function rb(o: any) { return o.b; } function rc(o: any) { return o.c; }
function del(o: any, k: string) { "use strict"; try { return delete o[k]; } catch (e: any) { return e.constructor.name; } }
function delB(o: any) { "use strict"; try { return delete o.b; } catch (e: any) { return e.constructor.name; } }
const f = mk(1), s = mk(2), n = mk(3), plain = mk(4);
Object.freeze(f); Object.seal(s);
Object.defineProperty(n, "b", { configurable: false });
console.log(delB(f), Reflect.deleteProperty(f, "a"), ra(f), rb(f), rc(f), JSON.stringify(f));
console.log(delB(s), Reflect.deleteProperty(s, "c"), ra(s), rb(s), rc(s), JSON.stringify(s));
console.log(delB(n), del(n, "a"), ra(n), rb(n), rc(n), JSON.stringify(n));
console.log(delB(plain), del(plain, "zz"), ra(plain), rb(plain), rc(plain), JSON.stringify(plain));
console.log(Object.isFrozen(f), Object.isSealed(s), Object.isFrozen(plain));
