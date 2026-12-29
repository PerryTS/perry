// A typed array on another prototype chain than the one it was born with reads
// `length` from that chain: `undefined` where the chain holds none.
{
  const a: any = new Uint16Array(3);
  a.__proto__ = {};
  function len(x: any): number { return x.length; }
  console.log(len(a) + 1);
}
{
  const a: any = new Uint16Array(3); a[0] = 5; a[1] = 6; a[2] = 7;
  a.__proto__ = {};
  const n: number = a.length;
  console.log(n + 1, n * 2, n - 1, n > 1 ? "big" : "small", n === 3, Math.max(n, 1), n | 0, n >>> 0, -n);
  let s = 0; for (let i = 0; i < n; i++) s += a[i]; console.log("loop", s);
  const out: number[] = []; for (let i = 0; i < a.length; i++) out.push(a[i]); console.log(out.length);
  function sum(x: any): number { let t = 0; for (let i = 0; i < x.length; i++) t += x[i]; return t; } console.log(sum(a));
  function half(x: any): number { return x.length / 2; } console.log(half(a));
  function isBig(x: any): boolean { return x.length > 2; } console.log(isBig(a));
  function idx(x: any): any { return x[x.length - 1]; } console.log(idx(a));
  const o = { len: a.length as number }; console.log(o.len + 1);
  const arr2 = [a.length, a.length + 1]; console.log(arr2.join(","));
}
{
  class G {}
  const a: any = Reflect.construct(Int8Array, [3], G);
  function len(x: any): number { return x.length; }
  console.log(len(a) + 1, len(a) * 2, len(a) > 1 ? "big" : "small");
}
