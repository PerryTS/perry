// A constructor with another prototype changes its statics and what species
// reads, not the methods of its instances.
const a: any = new Uint8Array([3, 1, 2, 4]);
class P { static get [Symbol.species]() { return Uint16Array; } }
const TA = Object.getPrototypeOf(Uint8Array);
const before = a.subarray(1);
const out: string[] = [before.constructor.name + " " + before.join()];
Object.setPrototypeOf(Uint8Array, P);
out.push(typeof (Uint8Array as any)[["o", "f"].join("")]);
a.set([9], 1);
out.push(a.join(), a.fill(5, 3).join(), a.sort().join(), a.copyWithin(0, 1).join());
const s = a.slice(1), v = a.subarray(0, 2);
Object.setPrototypeOf(Uint8Array, TA);
out.push(s.constructor.name + " " + s.join(), v.constructor.name + " " + v.length);
console.log(out.join("\n"));
