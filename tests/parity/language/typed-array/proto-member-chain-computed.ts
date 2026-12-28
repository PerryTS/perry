// A write under a computed key on a prototype of the chain.
const key = (s: string) => s.split("").reverse().join("");
const TA: any = Object.getPrototypeOf(Int8Array.prototype);
const a: any = new Uint8Array([3, 1, 2]);
const f: any = new Float64Array([3, 1, 2]);
console.log(a.subarray(1).join(), f.fill(1, 1).join());
try { TA[key("yarrabus")] = () => "new subarray"; } catch (e: any) { console.log(e.name); }
try { Object.defineProperty(Float64Array.prototype, key("llif"), { get() { return () => "kind fill"; } }); } catch (e: any) { console.log(e.name); }
console.log(String(a.subarray(1)), String(f.fill(1, 1)), String(a.fill(1)));
