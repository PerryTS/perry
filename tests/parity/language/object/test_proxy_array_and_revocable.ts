// A proxy of an array is an array, and a revocable proxy throws once revoked.
const p: any = new Proxy([1, 2, 3], {});
function local(): string { const r: any = new Proxy([4], {}); return [Array.isArray(r), r.length, r[0]].join(); }
console.log(Array.isArray(p), Array.isArray(new Proxy(p, {})), Array.isArray(new Proxy({}, {})), local());
console.log(p.length, p[1], p.map((x: number) => x * 2).join(), [...p].join());
function revocable(): void {
  const r: any = Proxy.revocable([] as any, { get: (t: any, k: any) => k === "z" ? "trap" : t[k] });
  console.log(Array.isArray(r.proxy), r.proxy.z, r.proxy.length, typeof r.revoke);
  r.revoke();
  try { console.log(r.proxy.length); } catch (e: any) { console.log(e instanceof TypeError); }
  try { console.log(Array.isArray(r.proxy)); } catch (e: any) { console.log(e instanceof TypeError); }
}
revocable();
