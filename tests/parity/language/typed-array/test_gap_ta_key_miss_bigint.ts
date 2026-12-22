// A typed-array read whose key may be a BigInt. The digits of a BigInt past 2^53 may spell no canonical numeric string
// (ECMA-262 7.1.21), so that key is an ordinary property name and the read walks the chain.

const t = new Uint8Array([9, 0, 7, 200, 5, 31, 2, 64]);
const keys = new Uint8Array([3, 0, 7, 8, 255, 5, 1, 6]);
const big = new BigUint64Array([1n, 3n, 10n ** 19n, 8n]);
(Uint8Array.prototype as any)["1000000000000000000000"] = "named";
function byBig(i: number): string {
  const x: any = (t as any)[big[i] as any];
  const y: any = (t as any)[big[i] as any] || 12;
  return x + "|" + y;
}
for (const i of [0, 1, 2, 3, 4, -1]) console.log("big", i, byBig(i));
function byAny(k: any): string {
  return String((t as any)[k]) + "|" + ((t as any)[k] || 12);
}
for (const k of [1n, 8n, -1n, 10n ** 21n, 2, undefined, keys[99]]) console.log("any", byAny(k));
