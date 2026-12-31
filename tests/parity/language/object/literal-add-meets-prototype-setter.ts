// A key added to an object literal that stays in its function still meets a
// setter or a read-only property of Object.prototype.
const f: any = function (this: any) { this.a = 2; };
const before = () => { const o: any = { a: 1 }; o.constructor = 5; return o.a + " " + o.constructor; };
const after = () => { const o: any = { a: 1 }; o.constructor = 5; return o.a; };
const kept = () => { const o: any = { a: 1 }; o.constructor = 5; return typeof o.constructor; };
console.log(before());
(Object.prototype as any).__defineSetter__("constructor", f);
console.log(after());
const o: any = { a: 1 };
o.constructor = 5;
console.log(o.a);
Object.defineProperty(Object.prototype, "constructor", { value: Object, writable: false, configurable: true });
const sloppy = new Function("o", "o.constructor = 5; return typeof o.constructor;");
console.log(sloppy({ a: 1 }));
try { console.log(kept()); } catch (e: any) { console.log(e.name); }
