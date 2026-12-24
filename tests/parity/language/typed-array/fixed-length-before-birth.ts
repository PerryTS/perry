// Loops over a typed array of fixed length that run before the binding holds
// it: `const` and `let` throw a ReferenceError, an empty `var` or `let` a
// TypeError, and nothing is read or written. Each loop once more afterwards.
const log: string[] = [];
let ticks: number[][] = [];
function tick(i: number): number { ticks.push([i, i + 1]); if (ticks.length > 50) ticks = []; return i & 1; }
const run = (name: string, f: (from: number, n: number) => any): void => {
  for (const [from, n] of [[0, 3], [1000, 3], [6000, 2], [0, 0]]) { let r: any; try { r = f(from, n); } catch (e) { r = (e as Error).name; } log.push(name + " " + from + " " + n + ": " + r); }
};
function konst_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += aConst[from + i]; return s; }
function konst_store(from: number, n: number): any { for (let i = 0; i < n; i++) aConst[from + i] = i + 7; return "stored"; }
function konst_add(from: number, n: number): any { for (let i = 0; i < n; i++) aConst[from + i]++; return "added"; }
function konst_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aConst[i]; aConst[from + i] = s; aConst[i + 1] += 2; } return s; }
function konst_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aConst[from + i] + tick(i); s += aConst[i]; } return s; }
function konst_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { aConst[from + i] = i + tick(i); aConst[i] = 3; } return "stored"; }
function konst_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { aConst[from + i]++; tick(i); aConst[i] += 2; } return "added"; }
function lets_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += aLet[from + i]; return s; }
function lets_store(from: number, n: number): any { for (let i = 0; i < n; i++) aLet[from + i] = i + 7; return "stored"; }
function lets_add(from: number, n: number): any { for (let i = 0; i < n; i++) aLet[from + i]++; return "added"; }
function lets_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aLet[i]; aLet[from + i] = s; aLet[i + 1] += 2; } return s; }
function lets_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aLet[from + i] + tick(i); s += aLet[i]; } return s; }
function lets_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { aLet[from + i] = i + tick(i); aLet[i] = 3; } return "stored"; }
function lets_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { aLet[from + i]++; tick(i); aLet[i] += 2; } return "added"; }
function vars_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += aVar[from + i]; return s; }
function vars_store(from: number, n: number): any { for (let i = 0; i < n; i++) aVar[from + i] = i + 7; return "stored"; }
function vars_add(from: number, n: number): any { for (let i = 0; i < n; i++) aVar[from + i]++; return "added"; }
function vars_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aVar[i]; aVar[from + i] = s; aVar[i + 1] += 2; } return s; }
function vars_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aVar[from + i] + tick(i); s += aVar[i]; } return s; }
function vars_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { aVar[from + i] = i + tick(i); aVar[i] = 3; } return "stored"; }
function vars_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { aVar[from + i]++; tick(i); aVar[i] += 2; } return "added"; }
function assigned_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += aLater[from + i]; return s; }
function assigned_store(from: number, n: number): any { for (let i = 0; i < n; i++) aLater[from + i] = i + 7; return "stored"; }
function assigned_add(from: number, n: number): any { for (let i = 0; i < n; i++) aLater[from + i]++; return "added"; }
function assigned_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aLater[i]; aLater[from + i] = s; aLater[i + 1] += 2; } return s; }
function assigned_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aLater[from + i] + tick(i); s += aLater[i]; } return s; }
function assigned_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { aLater[from + i] = i + tick(i); aLater[i] = 3; } return "stored"; }
function assigned_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { aLater[from + i]++; tick(i); aLater[i] += 2; } return "added"; }
function never_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += aNever[from + i]; return s; }
function never_store(from: number, n: number): any { for (let i = 0; i < n; i++) aNever[from + i] = i + 7; return "stored"; }
function never_add(from: number, n: number): any { for (let i = 0; i < n; i++) aNever[from + i]++; return "added"; }
function never_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aNever[i]; aNever[from + i] = s; aNever[i + 1] += 2; } return s; }
function never_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aNever[from + i] + tick(i); s += aNever[i]; } return s; }
function never_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { aNever[from + i] = i + tick(i); aNever[i] = 3; } return "stored"; }
function never_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { aNever[from + i]++; tick(i); aNever[i] += 2; } return "added"; }
function holder_read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += Holder.pages[from + i]; return s; }
function holder_store(from: number, n: number): any { for (let i = 0; i < n; i++) Holder.pages[from + i] = i + 7; return "stored"; }
function holder_add(from: number, n: number): any { for (let i = 0; i < n; i++) Holder.pages[from + i]++; return "added"; }
function holder_mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += Holder.pages[i]; Holder.pages[from + i] = s; Holder.pages[i + 1] += 2; } return s; }
function holder_heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += Holder.pages[from + i] + tick(i); s += Holder.pages[i]; } return s; }
function holder_heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { Holder.pages[from + i] = i + tick(i); Holder.pages[i] = 3; } return "stored"; }
function holder_heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { Holder.pages[from + i]++; tick(i); Holder.pages[i] += 2; } return "added"; }
const closures = {
  read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += aClosed[from + i]; return s; },
  store(from: number, n: number): any { for (let i = 0; i < n; i++) aClosed[from + i] = i + 7; return "stored"; },
  add(from: number, n: number): any { for (let i = 0; i < n; i++) aClosed[from + i]++; return "added"; },
  mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aClosed[i]; aClosed[from + i] = s; aClosed[i + 1] += 2; } return s; },
  heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aClosed[from + i] + tick(i); s += aClosed[i]; } return s; },
  heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { aClosed[from + i] = i + tick(i); aClosed[i] = 3; } return "stored"; },
  heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { aClosed[from + i]++; tick(i); aClosed[i] += 2; } return "added"; },
};
class Reader {
  read(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += aMember[from + i]; return s; }
  store(from: number, n: number): any { for (let i = 0; i < n; i++) aMember[from + i] = i + 7; return "stored"; }
  add(from: number, n: number): any { for (let i = 0; i < n; i++) aMember[from + i]++; return "added"; }
  mixed(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aMember[i]; aMember[from + i] = s; aMember[i + 1] += 2; } return s; }
  heldRead(from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += aMember[from + i] + tick(i); s += aMember[i]; } return s; }
  heldStore(from: number, n: number): any { for (let i = 0; i < n; i++) { aMember[from + i] = i + tick(i); aMember[i] = 3; } return "stored"; }
  heldAdd(from: number, n: number): any { for (let i = 0; i < n; i++) { aMember[from + i]++; tick(i); aMember[i] += 2; } return "added"; }
}
const reader = new Reader();
function local_read(from: number, n: number): any {
  const early = (): any => { let s = 0; for (let i = 0; i < n; i++) s += a[from + i]; return s; };
  const tried = (f: () => any): any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const first = tried(early);
  const a = new Uint32Array(5000);
  return first + "," + early() + "," + a[1];
}
function hoisted_read(from: number, n: number): any {
  var out = "";
  try { var s = 0; for (let i = 0; i < n; i++) s += a[from + i]; out += s; } catch (e) { out += (e as Error).name; }
  var a = new Uint32Array(5000);
  a[2] = 5;
  var s = 0; for (let i = 0; i < n; i++) s += a[from + i]; out += s;
  return out + "," + a[0] + "," + a[2];
}
function direct_read(from: number, n: number): any {
  let out = "";
  try { let s = 0; for (let i = 0; i < n; i++) s += a[from + i]; out += s; } catch (e) { out += (e as Error).name; }
  const a = new Uint32Array(5000);
  let s = 0; for (let i = 0; i < n; i++) s += a[from + i]; out += s;
  return out + "," + a[0] + "," + a[2];
}
function parameter_read(from: number, n: number): any { return over_read(new Uint32Array(5000), from, n); }
function over_read(a: Uint32Array, from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += a[from + i]; return s; }
function inLoop_read(from: number, n: number): any {
  let a!: Uint32Array, out = "";
  const make = (): void => { a = new Uint32Array(5000); };
  for (let t = 0; t < 3; t++) { if (t === 1) make(); out += part() + ","; }
  return out;
  function part(): any { try { let s = 0; for (let i = 0; i < n; i++) s += a[from + i]; return s; } catch (e) { return (e as Error).name; } }
}
function inLoopVar_read(from: number, n: number): any {
  var a: Uint32Array, out = "";
  for (let i = 0; i < n + 2; i++) { if (i === from % 2) a = born(); try { a[from + i] = i; out += a[from + i] + a[i] + ","; a[i]++; } catch (e) { out += (e as Error).name; } }
  return out + tick(n);
}
function local_store(from: number, n: number): any {
  const early = (): any => { for (let i = 0; i < n; i++) a[from + i] = i + 7; return "stored"; };
  const tried = (f: () => any): any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const first = tried(early);
  const a = new Uint32Array(5000);
  return first + "," + early() + "," + a[1];
}
function hoisted_store(from: number, n: number): any {
  var out = "";
  try { for (let i = 0; i < n; i++) a[from + i] = i + 7; out += "stored"; } catch (e) { out += (e as Error).name; }
  var a = new Uint32Array(5000);
  a[2] = 5;
  for (let i = 0; i < n; i++) a[from + i] = i + 7; out += "stored";
  return out + "," + a[0] + "," + a[2];
}
function direct_store(from: number, n: number): any {
  let out = "";
  try { for (let i = 0; i < n; i++) a[from + i] = i + 7; out += "stored"; } catch (e) { out += (e as Error).name; }
  const a = new Uint32Array(5000);
  for (let i = 0; i < n; i++) a[from + i] = i + 7; out += "stored";
  return out + "," + a[0] + "," + a[2];
}
function parameter_store(from: number, n: number): any { return over_store(new Uint32Array(5000), from, n); }
function over_store(a: Uint32Array, from: number, n: number): any { for (let i = 0; i < n; i++) a[from + i] = i + 7; return "stored"; }
function inLoop_store(from: number, n: number): any {
  let a!: Uint32Array, out = "";
  const make = (): void => { a = new Uint32Array(5000); };
  for (let t = 0; t < 3; t++) { if (t === 1) make(); out += part() + ","; }
  return out;
  function part(): any { try { for (let i = 0; i < n; i++) a[from + i] = i + 7; return "stored"; } catch (e) { return (e as Error).name; } }
}
function inLoopVar_store(from: number, n: number): any {
  var a: Uint32Array, out = "";
  for (let i = 0; i < n + 2; i++) { if (i === from % 2) a = born(); try { a[from + i] = i; out += a[from + i] + a[i] + ","; a[i]++; } catch (e) { out += (e as Error).name; } }
  return out + tick(n);
}
function local_add(from: number, n: number): any {
  const early = (): any => { for (let i = 0; i < n; i++) a[from + i]++; return "added"; };
  const tried = (f: () => any): any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const first = tried(early);
  const a = new Uint32Array(5000);
  return first + "," + early() + "," + a[1];
}
function hoisted_add(from: number, n: number): any {
  var out = "";
  try { for (let i = 0; i < n; i++) a[from + i]++; out += "added"; } catch (e) { out += (e as Error).name; }
  var a = new Uint32Array(5000);
  a[2] = 5;
  for (let i = 0; i < n; i++) a[from + i]++; out += "added";
  return out + "," + a[0] + "," + a[2];
}
function direct_add(from: number, n: number): any {
  let out = "";
  try { for (let i = 0; i < n; i++) a[from + i]++; out += "added"; } catch (e) { out += (e as Error).name; }
  const a = new Uint32Array(5000);
  for (let i = 0; i < n; i++) a[from + i]++; out += "added";
  return out + "," + a[0] + "," + a[2];
}
function parameter_add(from: number, n: number): any { return over_add(new Uint32Array(5000), from, n); }
function over_add(a: Uint32Array, from: number, n: number): any { for (let i = 0; i < n; i++) a[from + i]++; return "added"; }
function inLoop_add(from: number, n: number): any {
  let a!: Uint32Array, out = "";
  const make = (): void => { a = new Uint32Array(5000); };
  for (let t = 0; t < 3; t++) { if (t === 1) make(); out += part() + ","; }
  return out;
  function part(): any { try { for (let i = 0; i < n; i++) a[from + i]++; return "added"; } catch (e) { return (e as Error).name; } }
}
function inLoopVar_add(from: number, n: number): any {
  var a: Uint32Array, out = "";
  for (let i = 0; i < n + 2; i++) { if (i === from % 2) a = born(); try { a[from + i] = i; out += a[from + i] + a[i] + ","; a[i]++; } catch (e) { out += (e as Error).name; } }
  return out + tick(n);
}
function local_mixed(from: number, n: number): any {
  const early = (): any => { let s = 0; for (let i = 0; i < n; i++) { s += a[i]; a[from + i] = s; a[i + 1] += 2; } return s; };
  const tried = (f: () => any): any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const first = tried(early);
  const a = new Uint32Array(5000);
  return first + "," + early() + "," + a[1];
}
function hoisted_mixed(from: number, n: number): any {
  var out = "";
  try { var s = 0; for (let i = 0; i < n; i++) { s += a[i]; a[from + i] = s; a[i + 1] += 2; } out += s; } catch (e) { out += (e as Error).name; }
  var a = new Uint32Array(5000);
  a[2] = 5;
  var s = 0; for (let i = 0; i < n; i++) { s += a[i]; a[from + i] = s; a[i + 1] += 2; } out += s;
  return out + "," + a[0] + "," + a[2];
}
function direct_mixed(from: number, n: number): any {
  let out = "";
  try { let s = 0; for (let i = 0; i < n; i++) { s += a[i]; a[from + i] = s; a[i + 1] += 2; } out += s; } catch (e) { out += (e as Error).name; }
  const a = new Uint32Array(5000);
  let s = 0; for (let i = 0; i < n; i++) { s += a[i]; a[from + i] = s; a[i + 1] += 2; } out += s;
  return out + "," + a[0] + "," + a[2];
}
function parameter_mixed(from: number, n: number): any { return over_mixed(new Uint32Array(5000), from, n); }
function over_mixed(a: Uint32Array, from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += a[i]; a[from + i] = s; a[i + 1] += 2; } return s; }
function inLoop_mixed(from: number, n: number): any {
  let a!: Uint32Array, out = "";
  const make = (): void => { a = new Uint32Array(5000); };
  for (let t = 0; t < 3; t++) { if (t === 1) make(); out += part() + ","; }
  return out;
  function part(): any { try { let s = 0; for (let i = 0; i < n; i++) { s += a[i]; a[from + i] = s; a[i + 1] += 2; } return s; } catch (e) { return (e as Error).name; } }
}
function inLoopVar_mixed(from: number, n: number): any {
  var a: Uint32Array, out = "";
  for (let i = 0; i < n + 2; i++) { if (i === from % 2) a = born(); try { a[from + i] = i; out += a[from + i] + a[i] + ","; a[i]++; } catch (e) { out += (e as Error).name; } }
  return out + tick(n);
}
function local_heldRead(from: number, n: number): any {
  const early = (): any => { let s = 0; for (let i = 0; i < n; i++) { s += a[from + i] + tick(i); s += a[i]; } return s; };
  const tried = (f: () => any): any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const first = tried(early);
  const a = new Uint32Array(5000);
  return first + "," + early() + "," + a[1];
}
function hoisted_heldRead(from: number, n: number): any {
  var out = "";
  try { var s = 0; for (let i = 0; i < n; i++) { s += a[from + i] + tick(i); s += a[i]; } out += s; } catch (e) { out += (e as Error).name; }
  var a = new Uint32Array(5000);
  a[2] = 5;
  var s = 0; for (let i = 0; i < n; i++) { s += a[from + i] + tick(i); s += a[i]; } out += s;
  return out + "," + a[0] + "," + a[2];
}
function direct_heldRead(from: number, n: number): any {
  let out = "";
  try { let s = 0; for (let i = 0; i < n; i++) { s += a[from + i] + tick(i); s += a[i]; } out += s; } catch (e) { out += (e as Error).name; }
  const a = new Uint32Array(5000);
  let s = 0; for (let i = 0; i < n; i++) { s += a[from + i] + tick(i); s += a[i]; } out += s;
  return out + "," + a[0] + "," + a[2];
}
function parameter_heldRead(from: number, n: number): any { return over_heldRead(new Uint32Array(5000), from, n); }
function over_heldRead(a: Uint32Array, from: number, n: number): any { let s = 0; for (let i = 0; i < n; i++) { s += a[from + i] + tick(i); s += a[i]; } return s; }
function inLoop_heldRead(from: number, n: number): any {
  let a!: Uint32Array, out = "";
  const make = (): void => { a = new Uint32Array(5000); };
  for (let t = 0; t < 3; t++) { if (t === 1) make(); out += part() + ","; }
  return out;
  function part(): any { try { let s = 0; for (let i = 0; i < n; i++) { s += a[from + i] + tick(i); s += a[i]; } return s; } catch (e) { return (e as Error).name; } }
}
function inLoopVar_heldRead(from: number, n: number): any {
  var a: Uint32Array, out = "";
  for (let i = 0; i < n + 2; i++) { if (i === from % 2) a = born(); try { a[from + i] = i; out += a[from + i] + a[i] + ","; a[i]++; } catch (e) { out += (e as Error).name; } }
  return out + tick(n);
}
function local_heldStore(from: number, n: number): any {
  const early = (): any => { for (let i = 0; i < n; i++) { a[from + i] = i + tick(i); a[i] = 3; } return "stored"; };
  const tried = (f: () => any): any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const first = tried(early);
  const a = new Uint32Array(5000);
  return first + "," + early() + "," + a[1];
}
function hoisted_heldStore(from: number, n: number): any {
  var out = "";
  try { for (let i = 0; i < n; i++) { a[from + i] = i + tick(i); a[i] = 3; } out += "stored"; } catch (e) { out += (e as Error).name; }
  var a = new Uint32Array(5000);
  a[2] = 5;
  for (let i = 0; i < n; i++) { a[from + i] = i + tick(i); a[i] = 3; } out += "stored";
  return out + "," + a[0] + "," + a[2];
}
function direct_heldStore(from: number, n: number): any {
  let out = "";
  try { for (let i = 0; i < n; i++) { a[from + i] = i + tick(i); a[i] = 3; } out += "stored"; } catch (e) { out += (e as Error).name; }
  const a = new Uint32Array(5000);
  for (let i = 0; i < n; i++) { a[from + i] = i + tick(i); a[i] = 3; } out += "stored";
  return out + "," + a[0] + "," + a[2];
}
function parameter_heldStore(from: number, n: number): any { return over_heldStore(new Uint32Array(5000), from, n); }
function over_heldStore(a: Uint32Array, from: number, n: number): any { for (let i = 0; i < n; i++) { a[from + i] = i + tick(i); a[i] = 3; } return "stored"; }
function inLoop_heldStore(from: number, n: number): any {
  let a!: Uint32Array, out = "";
  const make = (): void => { a = new Uint32Array(5000); };
  for (let t = 0; t < 3; t++) { if (t === 1) make(); out += part() + ","; }
  return out;
  function part(): any { try { for (let i = 0; i < n; i++) { a[from + i] = i + tick(i); a[i] = 3; } return "stored"; } catch (e) { return (e as Error).name; } }
}
function inLoopVar_heldStore(from: number, n: number): any {
  var a: Uint32Array, out = "";
  for (let i = 0; i < n + 2; i++) { if (i === from % 2) a = born(); try { a[from + i] = i; out += a[from + i] + a[i] + ","; a[i]++; } catch (e) { out += (e as Error).name; } }
  return out + tick(n);
}
function local_heldAdd(from: number, n: number): any {
  const early = (): any => { for (let i = 0; i < n; i++) { a[from + i]++; tick(i); a[i] += 2; } return "added"; };
  const tried = (f: () => any): any => { try { return f(); } catch (e) { return (e as Error).name; } };
  const first = tried(early);
  const a = new Uint32Array(5000);
  return first + "," + early() + "," + a[1];
}
function hoisted_heldAdd(from: number, n: number): any {
  var out = "";
  try { for (let i = 0; i < n; i++) { a[from + i]++; tick(i); a[i] += 2; } out += "added"; } catch (e) { out += (e as Error).name; }
  var a = new Uint32Array(5000);
  a[2] = 5;
  for (let i = 0; i < n; i++) { a[from + i]++; tick(i); a[i] += 2; } out += "added";
  return out + "," + a[0] + "," + a[2];
}
function direct_heldAdd(from: number, n: number): any {
  let out = "";
  try { for (let i = 0; i < n; i++) { a[from + i]++; tick(i); a[i] += 2; } out += "added"; } catch (e) { out += (e as Error).name; }
  const a = new Uint32Array(5000);
  for (let i = 0; i < n; i++) { a[from + i]++; tick(i); a[i] += 2; } out += "added";
  return out + "," + a[0] + "," + a[2];
}
function parameter_heldAdd(from: number, n: number): any { return over_heldAdd(new Uint32Array(5000), from, n); }
function over_heldAdd(a: Uint32Array, from: number, n: number): any { for (let i = 0; i < n; i++) { a[from + i]++; tick(i); a[i] += 2; } return "added"; }
function inLoop_heldAdd(from: number, n: number): any {
  let a!: Uint32Array, out = "";
  const make = (): void => { a = new Uint32Array(5000); };
  for (let t = 0; t < 3; t++) { if (t === 1) make(); out += part() + ","; }
  return out;
  function part(): any { try { for (let i = 0; i < n; i++) { a[from + i]++; tick(i); a[i] += 2; } return "added"; } catch (e) { return (e as Error).name; } }
}
function inLoopVar_heldAdd(from: number, n: number): any {
  var a: Uint32Array, out = "";
  for (let i = 0; i < n + 2; i++) { if (i === from % 2) a = born(); try { a[from + i] = i; out += a[from + i] + a[i] + ","; a[i]++; } catch (e) { out += (e as Error).name; } }
  return out + tick(n);
}
function born(): Uint32Array { return new Uint32Array(5000); }
run("konst read early", konst_read);
run("konst store early", konst_store);
run("konst add early", konst_add);
run("konst mixed early", konst_mixed);
run("konst heldRead early", konst_heldRead);
run("konst heldStore early", konst_heldStore);
run("konst heldAdd early", konst_heldAdd);
run("lets read early", lets_read);
run("lets store early", lets_store);
run("lets add early", lets_add);
run("lets mixed early", lets_mixed);
run("lets heldRead early", lets_heldRead);
run("lets heldStore early", lets_heldStore);
run("lets heldAdd early", lets_heldAdd);
run("vars read early", vars_read);
run("vars store early", vars_store);
run("vars add early", vars_add);
run("vars mixed early", vars_mixed);
run("vars heldRead early", vars_heldRead);
run("vars heldStore early", vars_heldStore);
run("vars heldAdd early", vars_heldAdd);
run("holder read early", holder_read);
run("holder store early", holder_store);
run("holder add early", holder_add);
run("holder mixed early", holder_mixed);
run("holder heldRead early", holder_heldRead);
run("holder heldStore early", holder_heldStore);
run("holder heldAdd early", holder_heldAdd);
run("local read early", local_read);
run("local store early", local_store);
run("local add early", local_add);
run("local mixed early", local_mixed);
run("local heldRead early", local_heldRead);
run("local heldStore early", local_heldStore);
run("local heldAdd early", local_heldAdd);
run("direct read early", direct_read);
run("direct store early", direct_store);
run("direct add early", direct_add);
run("direct mixed early", direct_mixed);
run("direct heldRead early", direct_heldRead);
run("direct heldStore early", direct_heldStore);
run("direct heldAdd early", direct_heldAdd);
run("parameter read early", parameter_read);
run("parameter store early", parameter_store);
run("parameter add early", parameter_add);
run("parameter mixed early", parameter_mixed);
run("parameter heldRead early", parameter_heldRead);
run("parameter heldStore early", parameter_heldStore);
run("parameter heldAdd early", parameter_heldAdd);
run("hoisted read early", hoisted_read);
run("hoisted store early", hoisted_store);
run("hoisted add early", hoisted_add);
run("hoisted mixed early", hoisted_mixed);
run("hoisted heldRead early", hoisted_heldRead);
run("hoisted heldStore early", hoisted_heldStore);
run("hoisted heldAdd early", hoisted_heldAdd);
run("inLoop read early", inLoop_read);
run("inLoop store early", inLoop_store);
run("inLoop add early", inLoop_add);
run("inLoop mixed early", inLoop_mixed);
run("inLoop heldRead early", inLoop_heldRead);
run("inLoop heldStore early", inLoop_heldStore);
run("inLoop heldAdd early", inLoop_heldAdd);
run("inLoopVar read early", inLoopVar_read);
run("inLoopVar store early", inLoopVar_store);
run("inLoopVar add early", inLoopVar_add);
run("inLoopVar mixed early", inLoopVar_mixed);
run("inLoopVar heldRead early", inLoopVar_heldRead);
run("inLoopVar heldStore early", inLoopVar_heldStore);
run("inLoopVar heldAdd early", inLoopVar_heldAdd);
run("closures read early", closures.read);
run("closures store early", closures.store);
run("closures add early", closures.add);
run("closures mixed early", closures.mixed);
run("closures heldRead early", closures.heldRead);
run("closures heldStore early", closures.heldStore);
run("closures heldAdd early", closures.heldAdd);
run("reader read early", reader.read);
run("reader store early", reader.store);
run("reader add early", reader.add);
run("reader mixed early", reader.mixed);
run("reader heldRead early", reader.heldRead);
run("reader heldStore early", reader.heldStore);
run("reader heldAdd early", reader.heldAdd);
const aConst = new Uint32Array(5000);
let aLet = new Uint32Array(5000);
var aVar = new Uint32Array(5000);
const aClosed = new Uint32Array(5000);
const aMember = new Uint32Array(5000);
let aLater!: Uint32Array;
function assign(): void { aLater = new Uint32Array(5000); }
let aNever!: Uint32Array;
function assignNever(): void { aNever = new Uint32Array(5000); }
class Holder {
  static pages: Uint32Array = (Holder.early(), new Uint32Array(5000));
  static early(): void { run("static read", holder_read); run("static heldStore", holder_heldStore); }
}
if (log.length < 0) assignNever();
run("assigned read empty", assigned_read);
run("assigned store empty", assigned_store);
run("assigned add empty", assigned_add);
run("assigned mixed empty", assigned_mixed);
run("assigned heldRead empty", assigned_heldRead);
run("assigned heldStore empty", assigned_heldStore);
run("assigned heldAdd empty", assigned_heldAdd);
assign();
run("konst read late", konst_read);
run("konst store late", konst_store);
run("konst add late", konst_add);
run("konst mixed late", konst_mixed);
run("konst heldRead late", konst_heldRead);
run("konst heldStore late", konst_heldStore);
run("konst heldAdd late", konst_heldAdd);
run("lets read late", lets_read);
run("lets store late", lets_store);
run("lets add late", lets_add);
run("lets mixed late", lets_mixed);
run("lets heldRead late", lets_heldRead);
run("lets heldStore late", lets_heldStore);
run("lets heldAdd late", lets_heldAdd);
run("vars read late", vars_read);
run("vars store late", vars_store);
run("vars add late", vars_add);
run("vars mixed late", vars_mixed);
run("vars heldRead late", vars_heldRead);
run("vars heldStore late", vars_heldStore);
run("vars heldAdd late", vars_heldAdd);
run("assigned read late", assigned_read);
run("assigned store late", assigned_store);
run("assigned add late", assigned_add);
run("assigned mixed late", assigned_mixed);
run("assigned heldRead late", assigned_heldRead);
run("assigned heldStore late", assigned_heldStore);
run("assigned heldAdd late", assigned_heldAdd);
run("never read late", never_read);
run("never store late", never_store);
run("never add late", never_add);
run("never mixed late", never_mixed);
run("never heldRead late", never_heldRead);
run("never heldStore late", never_heldStore);
run("never heldAdd late", never_heldAdd);
run("holder read late", holder_read);
run("holder store late", holder_store);
run("holder add late", holder_add);
run("holder mixed late", holder_mixed);
run("holder heldRead late", holder_heldRead);
run("holder heldStore late", holder_heldStore);
run("holder heldAdd late", holder_heldAdd);
run("closures read late", closures.read);
run("closures store late", closures.store);
run("closures add late", closures.add);
run("closures mixed late", closures.mixed);
run("closures heldRead late", closures.heldRead);
run("closures heldStore late", closures.heldStore);
run("closures heldAdd late", closures.heldAdd);
run("reader read late", reader.read);
run("reader store late", reader.store);
run("reader add late", reader.add);
run("reader mixed late", reader.mixed);
run("reader heldRead late", reader.heldRead);
run("reader heldStore late", reader.heldStore);
run("reader heldAdd late", reader.heldAdd);
console.log(log.join("\n"));
export {};
