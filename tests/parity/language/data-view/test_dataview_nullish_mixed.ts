// Beside null: a non-DataView object with its own getUint32, an own
// getUint32 on a view, and a program-written DataView.prototype member. Each
// site runs the program's function where it applies and throws node's
// TypeError for null, with the arguments not evaluated.
class Fake { getUint32(i: number): number { return 42 + i; } }
function pick(n: number): any { return n === 0 ? null : n === 1 ? new Fake() : new DataView(new ArrayBuffer(8)); }
function rd(v: any, i: number): number { return v.getUint32(i); }
console.log(rd(pick(1), 1), rd(pick(2), 0));
try { rd(pick(0), 0); } catch (e: any) { console.log(e.constructor.name, e.message); }
const dv: any = new DataView(new ArrayBuffer(8));
dv.getUint32 = (_i: number) => 99;
function rd2(v: DataView | null): number { return v!.getUint32(0); }
console.log(rd2(dv), rd2(new DataView(new ArrayBuffer(8))));
try { rd2(null); } catch (e: any) { console.log(e.constructor.name, e.message); }
const log: string[] = [];
function eff(v: number): number { log.push("arg" + v); return v; }
function rd3(v: DataView | null, i: number): number { return v!.getInt16(eff(i)); }
(DataView.prototype as any).getInt16 = function (this: DataView, i: number) { return 1000 + i; };
console.log(rd3(new DataView(new ArrayBuffer(4)), 2));
try { rd3(null, 5); } catch (e: any) { console.log(e.constructor.name, e.message); }
console.log(log.join(","));
