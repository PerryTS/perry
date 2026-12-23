// A rejected top-level await: the reason reaches the catch as the value it is.
await 0;
class Box { v: any = 1; get() { return this.v; } }
const b = new Box();
try { await Promise.reject("text"); } catch (e: any) { b.v = e; }
console.log(b.get() + 1, typeof b.v, JSON.stringify(b));
await 2;
try { await Promise.reject({ code: 7 }); } catch (e: any) { console.log(e.code); }
console.log("end");
export {};
