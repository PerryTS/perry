// `Buffer.compare(a, b)` compares the bytes of two Uint8Arrays. It reads no
// `compare` member of the first argument: an object, a subclass or a string
// with its own `compare` is not called.
const u = new Uint8Array([1]);
try { const r: any = Buffer.compare({ compare() { return 42; } } as any, u); console.log("got", r); } catch (e: any) { console.log("threw", e.name); }
class X extends Uint8Array { compare(): number { return 99; } }
try { const r: any = Buffer.compare(new X(1), new Uint8Array(1)); console.log("got", r); } catch (e: any) { console.log("threw", e.name); }
const s: any = "abc"; (String.prototype as any).compare = function () { return 7; };
try { const r: any = Buffer.compare(s, u); console.log("got", r); } catch (e: any) { console.log("threw", e.name); }
const B: any = Buffer;
console.log(B.compare(Buffer.from([1, 2]), Buffer.from([1, 3])), Buffer.compare(Buffer.from("b"), Buffer.from("a")), Buffer.compare(u, new Uint8Array([1])));
let t = 0;
for (let i = 0; i < 1000; i++) t += Buffer.compare(Buffer.from([i & 3]), Buffer.from([1]));
console.log(t);
