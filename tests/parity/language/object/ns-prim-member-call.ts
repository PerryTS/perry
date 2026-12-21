// R-NS-PRIM-CALL (OBJTOUCH1): calling a namespace member whose value is a
// primitive (`Object.name`, `Object.length`) throws a TypeError; the call has no result.
class M { m() { return 1; } }
const b = new M();
let r: any = b;
console.log("start");
try { r = (Object as any).name(b); } catch (e) { console.log("name:", (e as Error).constructor.name); }
console.log("after1", r === b);
console.log(r.m());
try { r = (Object as any).length(b); } catch (e) { console.log("length:", (e as Error).constructor.name); }
console.log("after2", r === b);
console.log(typeof (Object as any).name, (Object as any).name, (Object as any).length);
