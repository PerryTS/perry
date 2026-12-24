// A direct `eval` finds a helper by its name after every written call of it
// was copied into its caller.
function total(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s + a[i]; return s; }
function copied(a: Uint8Array): number { let r = 0; for (let j = 0; j < 3; j++) r = r + total(a, j); return r; }
const a = new Uint8Array([1, 2, 3]);
console.log(copied(a));
try { console.log(eval("typeof total + ' ' + total(a, 3)")); } catch (e) { console.log((e as Error).name); }
