// R-TA-SITE-NULLISH-VIEW (F5, attack): beside a view and `null` the receiver
// may be a Number, a String or a plain Array. No such site is a typed-array
// site (`receiver:primitive` / not a typed array): a Number receiver reads
// `undefined` and drops the store, a plain Array grows.
function mk(n: number): [Uint8Array, number] {
  const u8 = new Uint8Array(n + 2);
  for (let i = 0; i < u8.length; i++) u8[i] = i + 1;
  return [u8.subarray(1), 1];
}
function rdNum(d: any, i: number): any {
  return d[i];
}
function wrNum(d: any, i: number, x: number): void {
  d[i] = x;
}
function incNum(d: any, i: number): any {
  return d[i]++;
}
function rdArr(d: any, i: number): any {
  return d[i];
}
function wrArr(d: any, i: number, x: number): void {
  d[i] = x;
}
function loopNum(d: any, n: number): string {
  let s = "";
  for (let i = 0; i < n; i++) s += d[i] + ";";
  return s;
}

const [v] = mk(6);
const arr: number[] = [10, 20];
const numRecvs: any[] = [v, null, 5, "xyz", undefined];
const arrRecvs: any[] = [v, undefined, arr];
function attempt(name: string, f: () => unknown): void {
  try {
    console.log(name, "ok", String(f()));
  } catch (e: any) {
    console.log(name, e instanceof TypeError, e.constructor.name, e.message);
  }
}
for (let r = 0; r < numRecvs.length; r++) {
  const d = numRecvs[r];
  attempt("rdNum" + r, () => rdNum(d, 1));
  attempt("wrNum" + r, () => wrNum(d, 1, 99));
  attempt("incNum" + r, () => incNum(d, 2));
  attempt("loopNum" + r, () => loopNum(d, 3));
}
for (let r = 0; r < arrRecvs.length; r++) {
  const d = arrRecvs[r];
  attempt("rdArr" + r, () => rdArr(d, 1));
  attempt("wrArr" + r, () => wrArr(d, 5, 7));
}
console.log(Array.from(v).join(","), arr.length, arr.join(","));
