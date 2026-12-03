class Arg {}
class Ret {}
class Target { set invoke(v: any) { console.log(v.setterWitness, this.thisWitness); } }
function getterHit() { console.log(1); }
const unknownSource: any = (globalThis as any)[String(Math.random())]();
const source: any = { invoke: new Arg(), get computed() { getterHit(); return new Ret(); } };
const target: any = new Target();
Object.assign(target, Math.random() ? unknownSource : source);
console.log(target.computed.getterWitness);
