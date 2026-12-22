// R-TA-SITE-NULLISH-VIEW (F4, attack): the view-or-nullish receiver's family
// has its buffer observed, so the facts must refuse the site (`view-open`)
// and not publish the nullish view arm: the buffer is transferred, the view
// is detached (length 0) and every read gives `undefined`, every store is
// dropped; `undefined` / `null` still throw.
function mk(n: number): [Uint8Array, number] {
  const u8 = new Uint8Array(n + 2);
  for (let i = 0; i < u8.length; i++) u8[i] = i + 1;
  return [u8.subarray(1), 1];
}
function rd(d: any, i: number): number {
  return d[i];
}
function wr(d: any, i: number, x: number): void {
  d[i] = x;
}
function sum(d: any, n: number): string {
  let s = 0;
  let u = 0;
  for (let i = 0; i < n; i++) {
    const x = d[i];
    if (x === undefined) u++;
    else s += x;
  }
  return s + "/" + u;
}
function bump(d: any, n: number): void {
  for (let i = 0; i < n; i++) d[i]++;
}

const [v] = mk(8);
console.log(rd(v, 0), sum(v, 8), v.length);
wr(v, 1, 50);
bump(v, 8);
console.log(sum(v, 8));
const b = v.buffer;
const t = (b as any).transfer();
console.log(b.byteLength, t.byteLength, v.length, v.byteOffset);
console.log(rd(v, 0), sum(v, 8));
wr(v, 1, 60);
bump(v, 8);
console.log(rd(v, 1), sum(v, 8), new Uint8Array(t)[2]);
for (const z of [undefined, null]) {
  for (const f of [() => rd(z as any, 0), () => wr(z as any, 0, 1), () => sum(z as any, 2), () => bump(z as any, 2)]) {
    try {
      console.log("no throw", f());
    } catch (e: any) {
      console.log(e instanceof TypeError, e.constructor.name, e.message);
    }
  }
}
