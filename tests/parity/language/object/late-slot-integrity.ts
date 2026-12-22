// R-LATE-SLOTS: freeze / seal / preventExtensions / setPrototypeOf after some
// late adds (no late slots then; parity).
const dict: any = {};
function make(id: number) { dict[id] = { h: id }; }
function addA(o: any) { o.a = o.h + 1; }
function addB(o: any) {
  try { o.b = o.h + 2; } catch (e) { console.log("throw", (e as Error).constructor.name); }
}
for (let i = 0; i < 5; i++) make(i);
const os = [dict[0], dict[1], dict[2], dict[3], dict[4]];
for (const o of os) addA(o);
Object.freeze(os[0]);
Object.seal(os[1]);
Object.preventExtensions(os[2]);
Object.setPrototypeOf(os[3], { b: "proto-b", c: 3 });
for (const o of os) addB(o);
for (const o of os) {
  console.log(o.h, o.a, o.b, o.c, Object.keys(o).join(","), JSON.stringify(o),
    Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o));
}
os[1].a = 50;
try { os[0].a = 60; } catch (e) { console.log("frozen write"); }
console.log(os[0].a, os[1].a);
