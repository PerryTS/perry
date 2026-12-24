// R-TA-INT-CMP: compares of typed-array element reads with each other and
// with constants, per kind: every operator, the u32 range above 2^31,
// NaN and -0 of the float kinds, out-of-range and negative keys on either
// side (undefined), and the integer constants around the int32 edges.

function cmpInt8(): string {
  const a = new Int8Array(8);
  const b = new Int8Array(8);
  const sa = [0, 1, -1, 127, -128, 5, 5, 0];
  const sb = [0, 2, -1, -128, 127, 5, 6, 0];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Int8Array", cmpInt8());

function cmpUint8(): string {
  const a = new Uint8Array(8);
  const b = new Uint8Array(8);
  const sa = [0, 1, 255, 128, 127, 5, 5, 0];
  const sb = [0, 2, 255, 127, 128, 5, 6, 0];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Uint8Array", cmpUint8());

function cmpUint8Clamped(): string {
  const a = new Uint8ClampedArray(8);
  const b = new Uint8ClampedArray(8);
  const sa = [0, 1, 255, 128, 127, 5, 5, 0];
  const sb = [0, 2, 255, 127, 128, 5, 6, 0];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Uint8ClampedArray", cmpUint8Clamped());

function cmpInt16(): string {
  const a = new Int16Array(8);
  const b = new Int16Array(8);
  const sa = [0, 1, -1, 32767, -32768, 5, 5, 0];
  const sb = [0, 2, -1, -32768, 32767, 5, 6, 0];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Int16Array", cmpInt16());

function cmpUint16(): string {
  const a = new Uint16Array(8);
  const b = new Uint16Array(8);
  const sa = [0, 1, 65535, 32768, 32767, 5, 5, 0];
  const sb = [0, 2, 65535, 32767, 32768, 5, 6, 0];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Uint16Array", cmpUint16());

function cmpInt32(): string {
  const a = new Int32Array(8);
  const b = new Int32Array(8);
  const sa = [0, 1, -1, 2147483647, -2147483648, 5, 5, 0];
  const sb = [0, 2, -1, -2147483648, 2147483647, 5, 6, 0];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Int32Array", cmpInt32());

function cmpUint32(): string {
  const a = new Uint32Array(8);
  const b = new Uint32Array(8);
  const sa = [0, 1, 4294967295, 2147483648, 2147483647, 5, 5, 0];
  const sb = [0, 2, 4294967295, 2147483647, 2147483648, 5, 6, 0];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Uint32Array", cmpUint32());

function cmpFloat32(): string {
  const a = new Float32Array(8);
  const b = new Float32Array(8);
  const sa = [0, -0, NaN, 1.5, -1.5, 5, NaN, Infinity];
  const sb = [-0, 0, NaN, 1.5, 1.25, 5, 1, Infinity];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Float32Array", cmpFloat32());

function cmpFloat64(): string {
  const a = new Float64Array(8);
  const b = new Float64Array(8);
  const sa = [0, -0, NaN, 2.5, -2.5, 5, NaN, -Infinity];
  const sb = [-0, 0, NaN, 2.5, 2.25, 5, 1, -Infinity];
  for (let i = 0; i < 8; i++) { a[i] = sa[i]; b[i] = sb[i]; }
  const r: string[] = [];
  for (let i = 0; i < 8; i++) {
    const f = (c: boolean) => (c ? "1" : "0");
    r.push(f(a[i] === b[i]) + f(a[i] !== b[i]) + f(a[i] == b[i]) + f(a[i] != b[i]) +
      f(a[i] < b[i]) + f(a[i] <= b[i]) + f(a[i] > b[i]) + f(a[i] >= b[i]) +
      f(a[i] === 0) + f(a[i] !== 5) + f(a[i] < 0) + f(a[i] >= 128) + f(a[i] === 2147483648) +
      f(a[i] > -1) + f(a[i] <= 4294967295) + f(a[i] === -2147483648));
  }
  let same = 0;
  for (let i = 0; i < 8; i++) { if (a[i] !== b[i]) break; same++; }
  r.push(String(same));
  let eqAll = 0;
  for (let i = 0; i < 10; i++) { if (a[i] === b[i]) eqAll++; }
  r.push(String(eqAll));
  const j = 9;
  const m = -1;
  r.push(String(a[j] === b[j]) + String(a[j] === b[0]) + String(a[0] === b[j]) + String(a[m] === b[m]) + String(a[m] < 1) + String(a[j] !== 0));
  return r.join(" ");
}
console.log("Float64Array", cmpFloat64());

// Mixed kinds: equal bits, different values.
function mixed(): string {
  const u = new Uint32Array(4);
  const s = new Int32Array(4);
  const vals = [4294967295, 2147483648, 7, 0];
  for (let i = 0; i < 4; i++) { u[i] = vals[i]; s[i] = vals[i]; }
  const r: string[] = [];
  for (let i = 0; i < 4; i++) r.push(String(u[i] === s[i]) + String(u[i] > s[i]) + String(u[i] < s[i]));
  return r.join(" ");
}
console.log("mixed", mixed());

const CLUSTER = 0x80000000;
function unchanged(chars: Uint32Array, before: Uint32Array, start: number, end: number): boolean {
  for (let at = start; at < end; at++) { if (chars[at] !== before[at]) return false; }
  for (let at = start; at < end; at++) { if (chars[at] >= CLUSTER && before[at] >= CLUSTER) return false; }
  return true;
}
const C1 = new Uint32Array(12).fill(32);
const C2 = new Uint32Array(12).fill(32);
C2[11] = 33;
console.log("unchanged", unchanged(C1, C2, 0, 11), unchanged(C1, C2, 0, 12), unchanged(C1, C2, 5, 30), unchanged(C1, C2, -2, 4), unchanged(C1, C2, 0.5, 3));
C1[3] = 0x80000001; C2[3] = 0x80000002;
console.log("cluster", unchanged(C1, C2, 0, 3), unchanged(C1, C1, 0, 12), unchanged(C1, C1, 4, 12));
