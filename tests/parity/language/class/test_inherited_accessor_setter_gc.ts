// Run with PERRY_GC_FORCE_EVACUATE=1 to move live objects during the setter.
let calls = 0;
class Base {
  saved: any = null;
  set payload(rhs: any) {
    calls++;
    if (typeof (globalThis as any).gc === "function") (globalThis as any).gc();
    this.saved = rhs;
  }
}
class Middle extends Base {}
class Leaf extends Middle {}
function assign(receiver: any, rhs: any) {
  const result = receiver.payload = rhs;
  console.log(result === rhs, receiver.saved === result, result.n, calls, receiver.payload);
}
for (let i = 0; i < 4; i++) assign(new Leaf(), { n: i });
