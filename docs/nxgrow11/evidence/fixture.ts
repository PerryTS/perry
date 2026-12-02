class Payload { witness = 17; }
class Target { set invoke(v: any) { sink(v); } }
function sink(v: any) { console.log(v.setterWitness); }
function picked() { console.log("picked"); }
function getterHit() { console.log("getter"); }
const unknownSource: any = (globalThis as any)[String(Math.random())]();
const target: any = new Target();
const source: any = { cb: picked, obj: new Payload(), invoke: picked, get computed() { getterHit(); return 4; } };
const empty: any = {};
Object.assign(target, unknownSource);
Object.assign(target, source); // replace only this operand for the open-only control
const next: any = { ...target };
console.log(target.obj.witness, next.obj.chainWitness);
target.cb();
console.log(target.cb.callableWitness);
const desc: any = Object.getOwnPropertyDescriptor(target, 'obj');
if (desc) console.log(desc.value.descriptorWitness);
for (const k of Object.keys(target)) console.log(target[k].enumWitness);
