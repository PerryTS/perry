// The test bounds the number `x`, never an access: the array may be shorter,
// another one, detached or resized when `x` is used.
const show = (f: () => unknown): string => {
  try {
    return String(f());
  } catch (e) {
    return (e as Error).name;
  }
};
const mk = (): number[] => [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
function setLength(x: number): string {
  const a = mk();
  const len = a.length;
  const r = len - x;
  if (r < 4) return "small";
  const before = a[x];
  a.length = 2;
  const after = a[x];
  a[x] = 77;
  return before + ":" + after + ":" + a[x] + ":" + a.length + ":" + (x | 0);
}
function direct(x: number): string {
  const a = mk();
  if (a.length - x < 4) return "small";
  a.length = 2;
  const after = a[x];
  a[x] = 77;
  return after + ":" + a[x] + ":" + a.length + ":" + JSON.stringify(a);
}
function popped(x: number): string {
  const a = mk();
  const len = a.length;
  if (len - x < 4) return "small";
  let s = "";
  while (a.length > 1) {
    a.pop();
    s += a[x] + ",";
  }
  a[x] = 5;
  return s + a.length;
}
function spliced(x: number): string {
  const a = mk();
  const len = a.length;
  const r = len - x;
  if (r < 4) return "small";
  a.splice(1, 9);
  const v = a[x];
  a[x] = 5;
  return v + ":" + a[x] + ":" + a.length;
}
function shrinkArg(a: number[], x: number): string {
  const len = a.length;
  const r = len - x;
  if (r < 4) return "small";
  const cut = () => {
    a.length = 0;
  };
  cut();
  const v = a[x];
  a[x] = 6;
  return v + ":" + a[x] + ":" + a.length;
}
function reassigned(x: number): string {
  let a = mk();
  const len = a.length;
  const r = len - x;
  if (r < 4) return "small";
  const first = a[x];
  a = [100, 200];
  const v = a[x];
  a[x] = 300;
  return first + ":" + v + ":" + a[x] + ":" + a.length;
}
function reassignedBetween(x: number): string {
  let a = mk();
  const len = a.length;
  const r = len - x;
  a = [100, 200];
  if (r < 4) return "small";
  const v = a[x];
  a[x] = 300;
  return v + ":" + a[x] + ":" + a.length;
}
function typedOther(x: number): string {
  let a = new Uint8Array(12).fill(9);
  const len = a.length;
  const r = len - x;
  if (r < 4) return "small";
  a = new Uint8Array(2);
  const v = a[x];
  a[x] = 3;
  return v + ":" + a[x] + ":" + a.length;
}
function detached(x: number): string {
  const b = new ArrayBuffer(12);
  const u = new Uint8Array(b).fill(7);
  const d = new DataView(b);
  const len = u.length;
  const r = len - x;
  if (r < 4) return "small";
  const v = u[x] + d.getUint32(x);
  (b as any).transfer();
  u[x] = 1;
  return v + ":" + u[x] + ":" + u.length + ":" + show(() => d.getUint32(x)) + ":" + show(() => d.setUint8(x, 1));
}
function detachedPlain(x: number): number {
  const b = new ArrayBuffer(12);
  const d = new DataView(b);
  const len = d.byteLength;
  const r = len - x;
  if (r < 4) return -1;
  (b as any).transfer();
  return d.getUint32(x);
}
function resized(x: number): string {
  const b = new (ArrayBuffer as any)(12, { maxByteLength: 64 });
  const u = new Uint8Array(b).fill(7);
  const d = new DataView(b);
  const len = u.length;
  const r = len - x;
  if (r < 4) return "small";
  const v = u[x] + d.getUint32(x);
  b.resize(2);
  u[x] = 1;
  const gone = u[x] + ":" + u.length + ":" + show(() => d.getUint32(x));
  b.resize(32);
  return v + ":" + gone + ":" + u[x] + ":" + u.length + ":" + d.getUint32(x);
}
function resizedPlain(x: number): number {
  const b = new (ArrayBuffer as any)(12, { maxByteLength: 64 });
  const d = new DataView(b);
  const len = d.byteLength;
  if (len - x < 4) return -1;
  b.resize(3);
  return d.getUint32(x);
}
// The same with a known length: here the test leaves `x` in [0, 8].
function known(x: number): string {
  const a = mk();
  const r = 12 - x;
  if (r < 4) return "small";
  const v = a[x];
  a.length = 2;
  const w = a[x];
  a[x] = 77;
  return v + ":" + w + ":" + a[x] + ":" + a.length + ":" + (x | 0) + (x <= 8);
}
function knownViews(x: number): string {
  const b = new (ArrayBuffer as any)(12, { maxByteLength: 64 });
  const u = new Uint8Array(b).fill(7);
  const d = new DataView(b);
  if (12 - x < 4) return "small";
  const v = u[x] + d.getUint32(x);
  b.resize(2);
  u[x] = 1;
  const w = u[x] + ":" + show(() => d.getUint32(x));
  b.transfer();
  u[x] = 1;
  return v + ":" + w + ":" + u[x] + ":" + show(() => d.getUint32(x)) + ":" + (x | 0) + (x <= 8);
}
for (let x = 0; x < 14; x++) {
  console.log(x, known(x), knownViews(x));
  console.log(x, setLength(x), direct(x), popped(x), spliced(x), shrinkArg(mk(), x));
  console.log(x, reassigned(x), reassignedBetween(x), typedOther(x), detached(x), resized(x));
  console.log(x, show(() => detachedPlain(x)), show(() => resizedPlain(x)));
}
