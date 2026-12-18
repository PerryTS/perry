// R-NS-PRIM-CALL attack: the same module calls `Object.name(b)` while it is a
// string (TypeError), then redefines it to a function and calls it again.
class M { m() { return 1; } }
const b = new M();
let r: any = b;
try { r = (Object as any).name(b); console.log("no"); } catch (e) { console.log("first", (e as Error).constructor.name); }
console.log(r === b, r.m());
Object.defineProperty(Object, "name", { value: (x: any) => { console.log("ran", x === b); return { m: () => 2 }; }, configurable: true });
try { r = (Object as any).name(b); } catch (e) { console.log("second threw", (e as Error).constructor.name); }
console.log(r === b, r.m());
