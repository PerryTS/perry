function tryIt(label: string, f: () => unknown): void {
  try { const r: any = f(); console.log(label, "ok", r.constructor.name, r.length); }
  catch (e) { console.log(label, (e as Error).constructor.name); }
}
class Big extends Uint8Array { static get [Symbol.species](): any { return BigInt64Array; } }
const a = new Big([1, 2, 3]);
tryIt("slice00", () => a.slice(0, 0));
tryIt("slice", () => a.slice(0, 2));
tryIt("mapEmpty", () => new Big(0).map((v) => v));
tryIt("filterNone", () => a.filter(() => false));
tryIt("subarray00", () => a.subarray(0, 0));
