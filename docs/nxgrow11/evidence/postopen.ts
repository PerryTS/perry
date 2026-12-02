class Payload {}
class Target {}
function picked() { console.log(7); }
const target: any = new Target();
const unknownSource: any = (globalThis as any)[String(Math.random())]();
Object.assign(target, unknownSource);
const named: any = { cb: picked, obj: new Payload(), nxUnused: 1 };
const table: any = { chosen: named };
Object.assign(target, table[target.choose]);
console.log(target.cb.callableWitness, target.obj.witness, target.other.siblingWitness);
