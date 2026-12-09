class First {}
class Later {}
class LateKey {}
class Target {}
const source: any = { obj: new First() };
const target: any = new Target();
const unknownSource: any = (globalThis as any)[String(Math.random())]();
Object.assign(target, unknownSource);
Object.assign(target, source);
const next: any = { ...target };
function grow() { source.obj = new Later(); source.fresh = new LateKey(); }
grow();
console.log(next.obj.witness, next.fresh.lateWitness, target.unrelated.siblingWitness);
