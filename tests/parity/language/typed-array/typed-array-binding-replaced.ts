// A variable that held a typed array, a DataView or a Buffer is replaced by a
// value of another type. Each read and store decides by that value's own tag:
// a string reads its character, null and undefined throw, an object reads its
// property, another typed array its own element. A receiver whose tag was
// dropped read memory at an address made of the string's characters.
// A string receiver is only read here: a store to it does not throw yet.
const pick: Record<string, () => any> = {
  sso: () => "xy",
  str: () => "longer than a short string",
  num: () => 42.5,
  tru: () => true,
  und: () => undefined,
  nul: () => null,
  big: () => 5n,
  arr: () => ["p", 2],
  obj: () => ({ 0: "z", length: 1 }),
  f32: () => new Float32Array([1.5, 2.5, 3.5]),
  i16: () => new Int16Array([300, -4]),
  u8: () => new Uint8Array([1, 2, 3]),
  buf: () => Buffer.from([4, 5, 6]),
};
function show(v: any): string {
  return typeof v === "function" ? "function" : typeof v + " " + String(v);
}
function report(label: string, parts: string[]) {
  console.log(label + ": " + parts.join(" | "));
}

// Int32Array
function i32Local(v: any): string[] {
  const o: string[] = [];
  let t: Int32Array = new Int32Array([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function i32Any(v: any): string[] {
  const o: string[] = [];
  let t: any = new Int32Array([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function i32Copy(v: any): string[] {
  const o: string[] = [];
  let t: Int32Array = new Int32Array([7, 8]);
  t = v;
  const c = t;
  try { o.push(show(c[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(c.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((c as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof c !== "string") {
    try { o.push(show(((c as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((c as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((c as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((c as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function i32Param(t: Int32Array): string[] {
  const o: string[] = [];
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
for (const n in pick) {
  report("i32 local " + n, i32Local(pick[n]()));
  report("i32 any " + n, i32Any(pick[n]()));
  report("i32 copy " + n, i32Copy(pick[n]()));
  report("i32 param " + n, i32Param(pick[n]()));
}

// Uint8Array
function u8Local(v: any): string[] {
  const o: string[] = [];
  let t: Uint8Array = new Uint8Array([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function u8Any(v: any): string[] {
  const o: string[] = [];
  let t: any = new Uint8Array([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function u8Copy(v: any): string[] {
  const o: string[] = [];
  let t: Uint8Array = new Uint8Array([7, 8]);
  t = v;
  const c = t;
  try { o.push(show(c[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(c.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((c as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof c !== "string") {
    try { o.push(show(((c as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((c as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((c as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((c as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function u8Param(t: Uint8Array): string[] {
  const o: string[] = [];
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
for (const n in pick) {
  report("u8 local " + n, u8Local(pick[n]()));
  report("u8 any " + n, u8Any(pick[n]()));
  report("u8 copy " + n, u8Copy(pick[n]()));
  report("u8 param " + n, u8Param(pick[n]()));
}

// Float64Array
function f64Local(v: any): string[] {
  const o: string[] = [];
  let t: Float64Array = new Float64Array([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function f64Any(v: any): string[] {
  const o: string[] = [];
  let t: any = new Float64Array([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function f64Copy(v: any): string[] {
  const o: string[] = [];
  let t: Float64Array = new Float64Array([7, 8]);
  t = v;
  const c = t;
  try { o.push(show(c[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(c.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((c as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof c !== "string") {
    try { o.push(show(((c as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((c as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((c as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((c as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function f64Param(t: Float64Array): string[] {
  const o: string[] = [];
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
for (const n in pick) {
  report("f64 local " + n, f64Local(pick[n]()));
  report("f64 any " + n, f64Any(pick[n]()));
  report("f64 copy " + n, f64Copy(pick[n]()));
  report("f64 param " + n, f64Param(pick[n]()));
}

// Buffer
function bufLocal(v: any): string[] {
  const o: string[] = [];
  let t: Buffer = Buffer.from([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function bufAny(v: any): string[] {
  const o: string[] = [];
  let t: any = Buffer.from([7, 8]);
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function bufCopy(v: any): string[] {
  const o: string[] = [];
  let t: Buffer = Buffer.from([7, 8]);
  t = v;
  const c = t;
  try { o.push(show(c[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(c.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((c as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof c !== "string") {
    try { o.push(show(((c as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((c as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((c as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((c as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function bufParam(t: Buffer): string[] {
  const o: string[] = [];
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.length)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
for (const n in pick) {
  report("buf local " + n, bufLocal(pick[n]()));
  report("buf any " + n, bufAny(pick[n]()));
  report("buf copy " + n, bufCopy(pick[n]()));
  report("buf param " + n, bufParam(pick[n]()));
}

// DataView
function dvLocal(v: any): string[] {
  const o: string[] = [];
  let t: DataView = new DataView(new ArrayBuffer(4));
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.byteLength)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function dvAny(v: any): string[] {
  const o: string[] = [];
  let t: any = new DataView(new ArrayBuffer(4));
  t = v;
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.byteLength)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function dvCopy(v: any): string[] {
  const o: string[] = [];
  let t: DataView = new DataView(new ArrayBuffer(4));
  t = v;
  const c = t;
  try { o.push(show(c[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(c.byteLength)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((c as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof c !== "string") {
    try { o.push(show(((c as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((c as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((c as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((c as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((c as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
function dvParam(t: DataView): string[] {
  const o: string[] = [];
  try { o.push(show(t[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[0] * 2)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[5])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(t.byteLength)); } catch (e: any) { o.push(e.name); }
  try { let n: any = ""; for (let i = 0; i < 2; i++) n = n + String((t as any)[i]) + ","; o.push(n); } catch (e: any) { o.push(e.name); }
  if (typeof t !== "string") {
    try { o.push(show(((t as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
    try { o.push(show(((t as any)[1] += 1))); } catch (e: any) { o.push(e.name); }
    try { o.push(show((t as any)[0]++)); } catch (e: any) { o.push(e.name); }
  }
  try { o.push(show((t as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((t as any)[1])); } catch (e: any) { o.push(e.name); }
  return o;
}
for (const n in pick) {
  report("dv local " + n, dvLocal(pick[n]()));
  report("dv any " + n, dvAny(pick[n]()));
  report("dv copy " + n, dvCopy(pick[n]()));
  report("dv param " + n, dvParam(pick[n]()));
}

// Top level, the replacement written in place.
let i32ssoA: any = new Int32Array([7, 8]);
i32ssoA = "x" as any;
const i32ssoAc = i32ssoA;
{
  const o: string[] = [];
  try { o.push(show(i32ssoA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32ssoA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32ssoAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32ssoA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 sso A", o);
}
let i32ssoT: Int32Array = new Int32Array([7, 8]);
i32ssoT = "x" as any;
const i32ssoTc = i32ssoT;
{
  const o: string[] = [];
  try { o.push(show(i32ssoT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32ssoT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32ssoTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32ssoT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 sso T", o);
}
let i32strA: any = new Int32Array([7, 8]);
i32strA = "longer than a short string" as any;
const i32strAc = i32strA;
{
  const o: string[] = [];
  try { o.push(show(i32strA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32strA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32strAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32strA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 str A", o);
}
let i32strT: Int32Array = new Int32Array([7, 8]);
i32strT = "longer than a short string" as any;
const i32strTc = i32strT;
{
  const o: string[] = [];
  try { o.push(show(i32strT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32strT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32strTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32strT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 str T", o);
}
let i32numA: any = new Int32Array([7, 8]);
i32numA = 42.5 as any;
const i32numAc = i32numA;
{
  const o: string[] = [];
  try { o.push(show(i32numA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32numA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32numAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32numA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32numAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32numA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 num A", o);
}
let i32numT: Int32Array = new Int32Array([7, 8]);
i32numT = 42.5 as any;
const i32numTc = i32numT;
{
  const o: string[] = [];
  try { o.push(show(i32numT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32numT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32numTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32numT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32numTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32numT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 num T", o);
}
let i32undA: any = new Int32Array([7, 8]);
i32undA = undefined as any;
const i32undAc = i32undA;
{
  const o: string[] = [];
  try { o.push(show(i32undA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32undA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32undAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32undA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32undAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32undA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 und A", o);
}
let i32undT: Int32Array = new Int32Array([7, 8]);
i32undT = undefined as any;
const i32undTc = i32undT;
{
  const o: string[] = [];
  try { o.push(show(i32undT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32undT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32undTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32undT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32undTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32undT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 und T", o);
}
let i32nulA: any = new Int32Array([7, 8]);
i32nulA = null as any;
const i32nulAc = i32nulA;
{
  const o: string[] = [];
  try { o.push(show(i32nulA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32nulA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32nulAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32nulA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32nulAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32nulA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 nul A", o);
}
let i32nulT: Int32Array = new Int32Array([7, 8]);
i32nulT = null as any;
const i32nulTc = i32nulT;
{
  const o: string[] = [];
  try { o.push(show(i32nulT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32nulT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32nulTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32nulT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32nulTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32nulT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 nul T", o);
}
let i32objA: any = new Int32Array([7, 8]);
i32objA = { 0: "z" } as any;
const i32objAc = i32objA;
{
  const o: string[] = [];
  try { o.push(show(i32objA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32objA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32objAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32objA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32objAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32objA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 obj A", o);
}
let i32objT: Int32Array = new Int32Array([7, 8]);
i32objT = { 0: "z" } as any;
const i32objTc = i32objT;
{
  const o: string[] = [];
  try { o.push(show(i32objT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32objT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32objTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32objT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32objTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32objT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 obj T", o);
}
let i32f32A: any = new Int32Array([7, 8]);
i32f32A = new Float32Array([1.5, 2.5]) as any;
const i32f32Ac = i32f32A;
{
  const o: string[] = [];
  try { o.push(show(i32f32A[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32f32A as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32f32Ac as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32f32A as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32f32Ac as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32f32A as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 f32 A", o);
}
let i32f32T: Int32Array = new Int32Array([7, 8]);
i32f32T = new Float32Array([1.5, 2.5]) as any;
const i32f32Tc = i32f32T;
{
  const o: string[] = [];
  try { o.push(show(i32f32T[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32f32T as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32f32Tc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32f32T as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((i32f32Tc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((i32f32T as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top i32 f32 T", o);
}
let u8ssoA: any = new Uint8Array([7, 8]);
u8ssoA = "x" as any;
const u8ssoAc = u8ssoA;
{
  const o: string[] = [];
  try { o.push(show(u8ssoA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8ssoA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8ssoAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8ssoA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 sso A", o);
}
let u8ssoT: Uint8Array = new Uint8Array([7, 8]);
u8ssoT = "x" as any;
const u8ssoTc = u8ssoT;
{
  const o: string[] = [];
  try { o.push(show(u8ssoT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8ssoT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8ssoTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8ssoT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 sso T", o);
}
let u8strA: any = new Uint8Array([7, 8]);
u8strA = "longer than a short string" as any;
const u8strAc = u8strA;
{
  const o: string[] = [];
  try { o.push(show(u8strA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8strA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8strAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8strA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 str A", o);
}
let u8strT: Uint8Array = new Uint8Array([7, 8]);
u8strT = "longer than a short string" as any;
const u8strTc = u8strT;
{
  const o: string[] = [];
  try { o.push(show(u8strT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8strT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8strTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8strT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 str T", o);
}
let u8numA: any = new Uint8Array([7, 8]);
u8numA = 42.5 as any;
const u8numAc = u8numA;
{
  const o: string[] = [];
  try { o.push(show(u8numA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8numA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8numAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8numA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8numAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8numA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 num A", o);
}
let u8numT: Uint8Array = new Uint8Array([7, 8]);
u8numT = 42.5 as any;
const u8numTc = u8numT;
{
  const o: string[] = [];
  try { o.push(show(u8numT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8numT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8numTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8numT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8numTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8numT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 num T", o);
}
let u8undA: any = new Uint8Array([7, 8]);
u8undA = undefined as any;
const u8undAc = u8undA;
{
  const o: string[] = [];
  try { o.push(show(u8undA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8undA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8undAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8undA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8undAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8undA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 und A", o);
}
let u8undT: Uint8Array = new Uint8Array([7, 8]);
u8undT = undefined as any;
const u8undTc = u8undT;
{
  const o: string[] = [];
  try { o.push(show(u8undT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8undT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8undTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8undT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8undTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8undT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 und T", o);
}
let u8nulA: any = new Uint8Array([7, 8]);
u8nulA = null as any;
const u8nulAc = u8nulA;
{
  const o: string[] = [];
  try { o.push(show(u8nulA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8nulA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8nulAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8nulA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8nulAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8nulA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 nul A", o);
}
let u8nulT: Uint8Array = new Uint8Array([7, 8]);
u8nulT = null as any;
const u8nulTc = u8nulT;
{
  const o: string[] = [];
  try { o.push(show(u8nulT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8nulT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8nulTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8nulT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8nulTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8nulT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 nul T", o);
}
let u8objA: any = new Uint8Array([7, 8]);
u8objA = { 0: "z" } as any;
const u8objAc = u8objA;
{
  const o: string[] = [];
  try { o.push(show(u8objA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8objA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8objAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8objA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8objAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8objA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 obj A", o);
}
let u8objT: Uint8Array = new Uint8Array([7, 8]);
u8objT = { 0: "z" } as any;
const u8objTc = u8objT;
{
  const o: string[] = [];
  try { o.push(show(u8objT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8objT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8objTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8objT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8objTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8objT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 obj T", o);
}
let u8f32A: any = new Uint8Array([7, 8]);
u8f32A = new Float32Array([1.5, 2.5]) as any;
const u8f32Ac = u8f32A;
{
  const o: string[] = [];
  try { o.push(show(u8f32A[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8f32A as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8f32Ac as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8f32A as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8f32Ac as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8f32A as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 f32 A", o);
}
let u8f32T: Uint8Array = new Uint8Array([7, 8]);
u8f32T = new Float32Array([1.5, 2.5]) as any;
const u8f32Tc = u8f32T;
{
  const o: string[] = [];
  try { o.push(show(u8f32T[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8f32T as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8f32Tc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8f32T as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((u8f32Tc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((u8f32T as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top u8 f32 T", o);
}
let f64ssoA: any = new Float64Array([7, 8]);
f64ssoA = "x" as any;
const f64ssoAc = f64ssoA;
{
  const o: string[] = [];
  try { o.push(show(f64ssoA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64ssoA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64ssoAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64ssoA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 sso A", o);
}
let f64ssoT: Float64Array = new Float64Array([7, 8]);
f64ssoT = "x" as any;
const f64ssoTc = f64ssoT;
{
  const o: string[] = [];
  try { o.push(show(f64ssoT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64ssoT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64ssoTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64ssoT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 sso T", o);
}
let f64strA: any = new Float64Array([7, 8]);
f64strA = "longer than a short string" as any;
const f64strAc = f64strA;
{
  const o: string[] = [];
  try { o.push(show(f64strA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64strA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64strAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64strA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 str A", o);
}
let f64strT: Float64Array = new Float64Array([7, 8]);
f64strT = "longer than a short string" as any;
const f64strTc = f64strT;
{
  const o: string[] = [];
  try { o.push(show(f64strT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64strT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64strTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64strT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 str T", o);
}
let f64numA: any = new Float64Array([7, 8]);
f64numA = 42.5 as any;
const f64numAc = f64numA;
{
  const o: string[] = [];
  try { o.push(show(f64numA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64numA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64numAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64numA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64numAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64numA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 num A", o);
}
let f64numT: Float64Array = new Float64Array([7, 8]);
f64numT = 42.5 as any;
const f64numTc = f64numT;
{
  const o: string[] = [];
  try { o.push(show(f64numT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64numT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64numTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64numT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64numTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64numT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 num T", o);
}
let f64undA: any = new Float64Array([7, 8]);
f64undA = undefined as any;
const f64undAc = f64undA;
{
  const o: string[] = [];
  try { o.push(show(f64undA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64undA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64undAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64undA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64undAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64undA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 und A", o);
}
let f64undT: Float64Array = new Float64Array([7, 8]);
f64undT = undefined as any;
const f64undTc = f64undT;
{
  const o: string[] = [];
  try { o.push(show(f64undT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64undT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64undTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64undT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64undTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64undT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 und T", o);
}
let f64nulA: any = new Float64Array([7, 8]);
f64nulA = null as any;
const f64nulAc = f64nulA;
{
  const o: string[] = [];
  try { o.push(show(f64nulA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64nulA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64nulAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64nulA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64nulAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64nulA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 nul A", o);
}
let f64nulT: Float64Array = new Float64Array([7, 8]);
f64nulT = null as any;
const f64nulTc = f64nulT;
{
  const o: string[] = [];
  try { o.push(show(f64nulT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64nulT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64nulTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64nulT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64nulTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64nulT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 nul T", o);
}
let f64objA: any = new Float64Array([7, 8]);
f64objA = { 0: "z" } as any;
const f64objAc = f64objA;
{
  const o: string[] = [];
  try { o.push(show(f64objA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64objA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64objAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64objA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64objAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64objA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 obj A", o);
}
let f64objT: Float64Array = new Float64Array([7, 8]);
f64objT = { 0: "z" } as any;
const f64objTc = f64objT;
{
  const o: string[] = [];
  try { o.push(show(f64objT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64objT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64objTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64objT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64objTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64objT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 obj T", o);
}
let f64f32A: any = new Float64Array([7, 8]);
f64f32A = new Float32Array([1.5, 2.5]) as any;
const f64f32Ac = f64f32A;
{
  const o: string[] = [];
  try { o.push(show(f64f32A[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64f32A as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64f32Ac as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64f32A as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64f32Ac as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64f32A as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 f32 A", o);
}
let f64f32T: Float64Array = new Float64Array([7, 8]);
f64f32T = new Float32Array([1.5, 2.5]) as any;
const f64f32Tc = f64f32T;
{
  const o: string[] = [];
  try { o.push(show(f64f32T[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64f32T as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64f32Tc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64f32T as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((f64f32Tc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((f64f32T as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top f64 f32 T", o);
}
let bufssoA: any = Buffer.from([7, 8]);
bufssoA = "x" as any;
const bufssoAc = bufssoA;
{
  const o: string[] = [];
  try { o.push(show(bufssoA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufssoA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufssoAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufssoA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf sso A", o);
}
let bufssoT: Buffer = Buffer.from([7, 8]);
bufssoT = "x" as any;
const bufssoTc = bufssoT;
{
  const o: string[] = [];
  try { o.push(show(bufssoT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufssoT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufssoTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufssoT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf sso T", o);
}
let bufstrA: any = Buffer.from([7, 8]);
bufstrA = "longer than a short string" as any;
const bufstrAc = bufstrA;
{
  const o: string[] = [];
  try { o.push(show(bufstrA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufstrA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufstrAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufstrA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf str A", o);
}
let bufstrT: Buffer = Buffer.from([7, 8]);
bufstrT = "longer than a short string" as any;
const bufstrTc = bufstrT;
{
  const o: string[] = [];
  try { o.push(show(bufstrT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufstrT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufstrTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufstrT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf str T", o);
}
let bufnumA: any = Buffer.from([7, 8]);
bufnumA = 42.5 as any;
const bufnumAc = bufnumA;
{
  const o: string[] = [];
  try { o.push(show(bufnumA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnumA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnumAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnumA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnumAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnumA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf num A", o);
}
let bufnumT: Buffer = Buffer.from([7, 8]);
bufnumT = 42.5 as any;
const bufnumTc = bufnumT;
{
  const o: string[] = [];
  try { o.push(show(bufnumT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnumT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnumTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnumT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnumTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnumT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf num T", o);
}
let bufundA: any = Buffer.from([7, 8]);
bufundA = undefined as any;
const bufundAc = bufundA;
{
  const o: string[] = [];
  try { o.push(show(bufundA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufundA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufundAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufundA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufundAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufundA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf und A", o);
}
let bufundT: Buffer = Buffer.from([7, 8]);
bufundT = undefined as any;
const bufundTc = bufundT;
{
  const o: string[] = [];
  try { o.push(show(bufundT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufundT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufundTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufundT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufundTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufundT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf und T", o);
}
let bufnulA: any = Buffer.from([7, 8]);
bufnulA = null as any;
const bufnulAc = bufnulA;
{
  const o: string[] = [];
  try { o.push(show(bufnulA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnulA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnulAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnulA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnulAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnulA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf nul A", o);
}
let bufnulT: Buffer = Buffer.from([7, 8]);
bufnulT = null as any;
const bufnulTc = bufnulT;
{
  const o: string[] = [];
  try { o.push(show(bufnulT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnulT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnulTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnulT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufnulTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufnulT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf nul T", o);
}
let bufobjA: any = Buffer.from([7, 8]);
bufobjA = { 0: "z" } as any;
const bufobjAc = bufobjA;
{
  const o: string[] = [];
  try { o.push(show(bufobjA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufobjA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufobjAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufobjA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufobjAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufobjA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf obj A", o);
}
let bufobjT: Buffer = Buffer.from([7, 8]);
bufobjT = { 0: "z" } as any;
const bufobjTc = bufobjT;
{
  const o: string[] = [];
  try { o.push(show(bufobjT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufobjT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufobjTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufobjT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((bufobjTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((bufobjT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf obj T", o);
}
let buff32A: any = Buffer.from([7, 8]);
buff32A = new Float32Array([1.5, 2.5]) as any;
const buff32Ac = buff32A;
{
  const o: string[] = [];
  try { o.push(show(buff32A[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((buff32A as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((buff32Ac as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((buff32A as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((buff32Ac as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((buff32A as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf f32 A", o);
}
let buff32T: Buffer = Buffer.from([7, 8]);
buff32T = new Float32Array([1.5, 2.5]) as any;
const buff32Tc = buff32T;
{
  const o: string[] = [];
  try { o.push(show(buff32T[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((buff32T as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((buff32Tc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((buff32T as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((buff32Tc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((buff32T as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top buf f32 T", o);
}
let dvssoA: any = new DataView(new ArrayBuffer(4));
dvssoA = "x" as any;
const dvssoAc = dvssoA;
{
  const o: string[] = [];
  try { o.push(show(dvssoA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvssoA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvssoAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvssoA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv sso A", o);
}
let dvssoT: DataView = new DataView(new ArrayBuffer(4));
dvssoT = "x" as any;
const dvssoTc = dvssoT;
{
  const o: string[] = [];
  try { o.push(show(dvssoT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvssoT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvssoTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvssoT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv sso T", o);
}
let dvstrA: any = new DataView(new ArrayBuffer(4));
dvstrA = "longer than a short string" as any;
const dvstrAc = dvstrA;
{
  const o: string[] = [];
  try { o.push(show(dvstrA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvstrA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvstrAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvstrA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv str A", o);
}
let dvstrT: DataView = new DataView(new ArrayBuffer(4));
dvstrT = "longer than a short string" as any;
const dvstrTc = dvstrT;
{
  const o: string[] = [];
  try { o.push(show(dvstrT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvstrT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvstrTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvstrT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv str T", o);
}
let dvnumA: any = new DataView(new ArrayBuffer(4));
dvnumA = 42.5 as any;
const dvnumAc = dvnumA;
{
  const o: string[] = [];
  try { o.push(show(dvnumA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnumA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnumAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnumA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnumAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnumA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv num A", o);
}
let dvnumT: DataView = new DataView(new ArrayBuffer(4));
dvnumT = 42.5 as any;
const dvnumTc = dvnumT;
{
  const o: string[] = [];
  try { o.push(show(dvnumT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnumT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnumTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnumT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnumTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnumT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv num T", o);
}
let dvundA: any = new DataView(new ArrayBuffer(4));
dvundA = undefined as any;
const dvundAc = dvundA;
{
  const o: string[] = [];
  try { o.push(show(dvundA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvundA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvundAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvundA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvundAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvundA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv und A", o);
}
let dvundT: DataView = new DataView(new ArrayBuffer(4));
dvundT = undefined as any;
const dvundTc = dvundT;
{
  const o: string[] = [];
  try { o.push(show(dvundT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvundT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvundTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvundT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvundTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvundT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv und T", o);
}
let dvnulA: any = new DataView(new ArrayBuffer(4));
dvnulA = null as any;
const dvnulAc = dvnulA;
{
  const o: string[] = [];
  try { o.push(show(dvnulA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnulA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnulAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnulA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnulAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnulA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv nul A", o);
}
let dvnulT: DataView = new DataView(new ArrayBuffer(4));
dvnulT = null as any;
const dvnulTc = dvnulT;
{
  const o: string[] = [];
  try { o.push(show(dvnulT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnulT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnulTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnulT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvnulTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvnulT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv nul T", o);
}
let dvobjA: any = new DataView(new ArrayBuffer(4));
dvobjA = { 0: "z" } as any;
const dvobjAc = dvobjA;
{
  const o: string[] = [];
  try { o.push(show(dvobjA[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvobjA as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvobjAc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvobjA as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvobjAc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvobjA as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv obj A", o);
}
let dvobjT: DataView = new DataView(new ArrayBuffer(4));
dvobjT = { 0: "z" } as any;
const dvobjTc = dvobjT;
{
  const o: string[] = [];
  try { o.push(show(dvobjT[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvobjT as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvobjTc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvobjT as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvobjTc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvobjT as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv obj T", o);
}
let dvf32A: any = new DataView(new ArrayBuffer(4));
dvf32A = new Float32Array([1.5, 2.5]) as any;
const dvf32Ac = dvf32A;
{
  const o: string[] = [];
  try { o.push(show(dvf32A[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvf32A as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvf32Ac as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvf32A as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvf32Ac as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvf32A as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv f32 A", o);
}
let dvf32T: DataView = new DataView(new ArrayBuffer(4));
dvf32T = new Float32Array([1.5, 2.5]) as any;
const dvf32Tc = dvf32T;
{
  const o: string[] = [];
  try { o.push(show(dvf32T[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvf32T as any)[0] | 0)); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvf32Tc as any)[0])); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvf32T as any)[0] = 9))); } catch (e: any) { o.push(e.name); }
  try { o.push(show(((dvf32Tc as any)[0] += 1))); } catch (e: any) { o.push(e.name); }
  try { o.push(show((dvf32T as any)[0])); } catch (e: any) { o.push(e.name); }
  report("top dv f32 T", o);
}
export {};
