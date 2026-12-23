// operand kinds, alone
"use strict";
function names(o: any): string { const d: any = Object.getOwnPropertyDescriptors(o); let s = ""; for (const k in d) s += k + ":" + (d[k].get ? "acc" : typeof d[k].value) + (d[k].enumerable ? "e" : "-") + (d[k].writable ? "w" : "-") + (d[k].configurable ? "c" : "-") + " "; return s + "| " + Object.keys(d).length; }
function f1(a: any, b: any) { return a; }
class K { static get sa() { return 1; } static sb = 2; static sm() { } get i() { return 1; } }
const arr: any = [1, "x", null]; arr.extra = 5;
console.log("array", names(arr));
console.log("typed", names(new Uint8Array([7, 8])));
console.log("string", names(new String("ab")));
console.log("prim", names("cd"), names(5), names(true));
const fd: any = Object.getOwnPropertyDescriptors(f1); console.log("fn", fd.name.value, fd.length.value, typeof fd.prototype.value, "name" in fd, "zz" in fd);
const kd: any = Object.getOwnPropertyDescriptors(K); console.log("class", typeof kd.sa.get, kd.sb.value, typeof kd.sm.value, kd.name.value, kd.length.value, typeof kd.prototype.value, kd.sa.value, kd.sb.get);
function args(..._r: any[]) { return Object.getOwnPropertyDescriptors(arguments) as any; }
const ad = args(4, 5); console.log("args", ad[0].value, ad[1].value, ad.length.value, ad.length.enumerable);
console.log("frozen", names(Object.freeze({ p: 1, get q() { return 2; } })));
const nul: any = Object.create(null); nul.z = 1; Object.defineProperty(nul, "g", { get() { return 3; }, enumerable: true }); console.log("null", names(nul));
console.log("proto", names(K.prototype));
