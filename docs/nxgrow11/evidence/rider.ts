class Target {}
class Payload {}
function picked() { console.log(7); }
const rider: any = Object;
rider.nxUnused = 1;
rider.nxChosen = picked;
rider.nxPayload = new Payload();
const target: any = new Target();
const unknownSource: any = (globalThis as any)[String(Math.random())]();
Object.assign(target, Math.random() ? unknownSource : rider);
console.log(target.nxPayload.witness, target.nxChosen.callableWitness, target.unrelated.siblingWitness);
