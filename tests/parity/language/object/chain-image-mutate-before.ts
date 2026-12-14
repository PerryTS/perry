// CHAINIMG: a program adds members to builtin prototypes before it first
// uses them (DEC 250 admits adds on every prototype except the add-locked
// Object/Function/Iterator ones); every inherited read, `in`, for-in and
// store must see the writes.
(Array.prototype as any).aearly = 3;
(Map.prototype as any).mearly = 4;
(Error.prototype as any).eearly = 5;
(RegExp.prototype as any).rearly = 6;
(String.prototype as any).searly = 7;
const TA: any = Object.getPrototypeOf(Uint8Array.prototype);
TA.tearly = 8;

const a: any = [1, 2];
const m: any = new Map([[1, 2]]);
const te: any = new TypeError("t");
const re: any = /x/g;
const u8: any = new Uint8Array(2);
const f64: any = new Float64Array(1);
console.log(a.aearly, m.mearly, te.eearly, re.rearly, "s".searly, u8.tearly, f64.tearly);
console.log("aearly" in a, "mearly" in m, "eearly" in te, "tearly" in u8, "aearly" in {});
console.log(typeof m.get, typeof te.toString, typeof re.exec, typeof u8.subarray, te.message);
const seenA: string[] = [];
for (const k in a) seenA.push(k);
console.log(seenA.join(","));
const seenE: string[] = [];
for (const k in te) seenE.push(k);
console.log(seenE.join(","));

// A non-writable inherited data property rejects a plain store.
Object.defineProperty(Array.prototype, "ro", { value: 9, writable: false, configurable: true });
try {
  a.ro = 10;
  console.log("store ok", a.ro, Object.prototype.hasOwnProperty.call(a, "ro"));
} catch (e) {
  console.log("store threw", (e as Error).constructor.name, a.ro);
}
// An inherited setter runs with the receiver.
let setTo: any = null;
Object.defineProperty(Map.prototype, "acc", {
  get() { return "got:" + (this instanceof Map); },
  set(v) { setTo = v; },
  configurable: true,
});
m.acc = 5;
console.log(m.acc, setTo, Object.prototype.hasOwnProperty.call(m, "acc"));

delete (Array.prototype as any).aearly;
delete (Array.prototype as any).ro;
delete (Map.prototype as any).acc;
delete (Map.prototype as any).mearly;
delete (Error.prototype as any).eearly;
delete TA.tearly;
console.log(a.aearly, a.ro, "acc" in m, m.mearly, te.eearly, u8.tearly, re.rearly);
console.log([3, 1, 2].sort().join(","), m.get(1), typeof m.toString, String(te));
