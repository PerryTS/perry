let hit = 0;
class X extends Uint8Array { set ["undefined"](v: any) { hit += v; } }
const A = new X(8); const keys = [0, 3];
function w(i: number, v: number) { const k: any = keys[i]; A[k] = v; }
w(1, 5); w(5, 6); console.log(hit, A.join(), A.length, Object.keys(A).join());
