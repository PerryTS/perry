class Payload {}
class Target {}
function picked() { console.log(7); }
const unknownSource: any = (globalThis as any)[String(Math.random())]();
const named: any = { cb: picked, obj: new Payload(), nxUnused: 1 };
const target: any = new Target();
Object.assign(target, Math.random() ? unknownSource : named);
console.log(target.obj.witness, target.cb.callableWitness, target.unrelated.siblingWitness);
const desc: any = Object.getOwnPropertyDescriptor(target, "obj");
if (desc) console.log(desc.value.descriptorWitness);
for (const k of Object.keys(target)) console.log(target[k].enumWitness);
