
function f_Int8(a: Int8Array, b: Int8Array, i: number, j: number): string {
  let out = "";
  const x = a[i];
  const y = b[j];
  const s = x + y;
  const d = x - y;
  const p = x * 3;
  const q = 5 * y + x;
  const big = x * 1048576 + y;
  out += (x < y) + "," + (x <= y) + "," + (x > y) + "," + (x >= y) + ";";
  out += (s < 10) + "," + (s >= d) + "," + (d <= p) + "," + (q > big) + "," + (y <= s) + ";";
  out += (x & y) + "," + (x | y) + "," + (x ^ y) + "," + (~x) + "," + (x >>> 16) + "," + (x >> 1) + "," + (x << 3) + "," + (x >>> 0) + "," + (s | 0) + "," + ((x + 1) | 0) + "," + (~s) + "," + (d >>> y) + ";";
  const o = x || 7;
  const o2 = x || y;
  const o3 = s || 11;
  const n = x && 9;
  const n2 = x && y;
  const n3 = s && 13;
  out += o + "," + o2 + "," + o3 + "," + n + "," + n2 + "," + n3 + ";";
  out += x + "," + y + "," + s + "," + d + "," + p + "," + q + "," + big + ";";
  out += (x === undefined) + "," + (s === undefined) + "," + (typeof x) + "," + (typeof s) + "," + (x == null) + "," + (n === undefined) + "," + (n2 === undefined) + "," + (o2 === undefined) + "," + (s !== s) + ";";
  let acc = 0;
  let trips = 0;
  for (let m = a[i]; m < b[j]; m++) {
    acc = (acc + (a[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc + "/" + trips + ";";
  let acc2 = 0;
  trips = 0;
  for (let m = a[i]; m >= b[j]; m--) {
    acc2 = (acc2 ^ (b[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc2 + "/" + trips + ";";
  let acc3 = 0;
  trips = 0;
  for (let m = x + 1; m <= y; m++) {
    acc3 = (acc3 + (a[m] | 0) + (m & 3)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc3 + "/" + trips + ";";
  let z = a[i];
  if (j > 2) z = x + 1;
  out += (z < 5) + "," + (z | 0) + "," + (z >= y) + ";";
  let w = a[i];
  if (j > 2) w = x + 1;
  out += w + "," + (w === undefined) + "," + (w < 5) + ";";
  let v = a[i];
  if (i > 1) v = b[j] - x;
  if (i > 3) v = v || 4;
  out += (v > 0) + "," + (v & 255) + "," + v + ";";
  return out;
}
function g_Int8(): string {
  const a = new Int8Array([0,-128,127,5,-1,3,2,1]);
  const b = new Int8Array([0,-128,127,5,-1,3,2,1]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 100, -1, 1.5, NaN, -0];
  let h = 0;
  let text = "";
  for (let i = 0; i < keys.length; i++) {
    for (let j = 0; j < keys.length; j++) {
      const r = f_Int8(a, b, keys[i], keys[j]);
      if (i < 3 && j < 3 || i === 9 || j === 10 || (i === 1 && j === 6) || (i === 11 && j === 13)) text += r + "\n";
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
    }
  }
  return text + "Int8 hash " + h;
}
console.log(g_Int8());

function f_Uint8(a: Uint8Array, b: Uint8Array, i: number, j: number): string {
  let out = "";
  const x = a[i];
  const y = b[j];
  const s = x + y;
  const d = x - y;
  const p = x * 3;
  const q = 5 * y + x;
  const big = x * 1048576 + y;
  out += (x < y) + "," + (x <= y) + "," + (x > y) + "," + (x >= y) + ";";
  out += (s < 10) + "," + (s >= d) + "," + (d <= p) + "," + (q > big) + "," + (y <= s) + ";";
  out += (x & y) + "," + (x | y) + "," + (x ^ y) + "," + (~x) + "," + (x >>> 16) + "," + (x >> 1) + "," + (x << 3) + "," + (x >>> 0) + "," + (s | 0) + "," + ((x + 1) | 0) + "," + (~s) + "," + (d >>> y) + ";";
  const o = x || 7;
  const o2 = x || y;
  const o3 = s || 11;
  const n = x && 9;
  const n2 = x && y;
  const n3 = s && 13;
  out += o + "," + o2 + "," + o3 + "," + n + "," + n2 + "," + n3 + ";";
  out += x + "," + y + "," + s + "," + d + "," + p + "," + q + "," + big + ";";
  out += (x === undefined) + "," + (s === undefined) + "," + (typeof x) + "," + (typeof s) + "," + (x == null) + "," + (n === undefined) + "," + (n2 === undefined) + "," + (o2 === undefined) + "," + (s !== s) + ";";
  let acc = 0;
  let trips = 0;
  for (let m = a[i]; m < b[j]; m++) {
    acc = (acc + (a[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc + "/" + trips + ";";
  let acc2 = 0;
  trips = 0;
  for (let m = a[i]; m >= b[j]; m--) {
    acc2 = (acc2 ^ (b[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc2 + "/" + trips + ";";
  let acc3 = 0;
  trips = 0;
  for (let m = x + 1; m <= y; m++) {
    acc3 = (acc3 + (a[m] | 0) + (m & 3)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc3 + "/" + trips + ";";
  let z = a[i];
  if (j > 2) z = x + 1;
  out += (z < 5) + "," + (z | 0) + "," + (z >= y) + ";";
  let w = a[i];
  if (j > 2) w = x + 1;
  out += w + "," + (w === undefined) + "," + (w < 5) + ";";
  let v = a[i];
  if (i > 1) v = b[j] - x;
  if (i > 3) v = v || 4;
  out += (v > 0) + "," + (v & 255) + "," + v + ";";
  return out;
}
function g_Uint8(): string {
  const a = new Uint8Array([0,255,127,5,200,3,2,1]);
  const b = new Uint8Array([0,255,127,5,200,3,2,1]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 100, -1, 1.5, NaN, -0];
  let h = 0;
  let text = "";
  for (let i = 0; i < keys.length; i++) {
    for (let j = 0; j < keys.length; j++) {
      const r = f_Uint8(a, b, keys[i], keys[j]);
      if (i < 3 && j < 3 || i === 9 || j === 10 || (i === 1 && j === 6) || (i === 11 && j === 13)) text += r + "\n";
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
    }
  }
  return text + "Uint8 hash " + h;
}
console.log(g_Uint8());

function f_Uint8Clamped(a: Uint8ClampedArray, b: Uint8ClampedArray, i: number, j: number): string {
  let out = "";
  const x = a[i];
  const y = b[j];
  const s = x + y;
  const d = x - y;
  const p = x * 3;
  const q = 5 * y + x;
  const big = x * 1048576 + y;
  out += (x < y) + "," + (x <= y) + "," + (x > y) + "," + (x >= y) + ";";
  out += (s < 10) + "," + (s >= d) + "," + (d <= p) + "," + (q > big) + "," + (y <= s) + ";";
  out += (x & y) + "," + (x | y) + "," + (x ^ y) + "," + (~x) + "," + (x >>> 16) + "," + (x >> 1) + "," + (x << 3) + "," + (x >>> 0) + "," + (s | 0) + "," + ((x + 1) | 0) + "," + (~s) + "," + (d >>> y) + ";";
  const o = x || 7;
  const o2 = x || y;
  const o3 = s || 11;
  const n = x && 9;
  const n2 = x && y;
  const n3 = s && 13;
  out += o + "," + o2 + "," + o3 + "," + n + "," + n2 + "," + n3 + ";";
  out += x + "," + y + "," + s + "," + d + "," + p + "," + q + "," + big + ";";
  out += (x === undefined) + "," + (s === undefined) + "," + (typeof x) + "," + (typeof s) + "," + (x == null) + "," + (n === undefined) + "," + (n2 === undefined) + "," + (o2 === undefined) + "," + (s !== s) + ";";
  let acc = 0;
  let trips = 0;
  for (let m = a[i]; m < b[j]; m++) {
    acc = (acc + (a[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc + "/" + trips + ";";
  let acc2 = 0;
  trips = 0;
  for (let m = a[i]; m >= b[j]; m--) {
    acc2 = (acc2 ^ (b[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc2 + "/" + trips + ";";
  let acc3 = 0;
  trips = 0;
  for (let m = x + 1; m <= y; m++) {
    acc3 = (acc3 + (a[m] | 0) + (m & 3)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc3 + "/" + trips + ";";
  let z = a[i];
  if (j > 2) z = x + 1;
  out += (z < 5) + "," + (z | 0) + "," + (z >= y) + ";";
  let w = a[i];
  if (j > 2) w = x + 1;
  out += w + "," + (w === undefined) + "," + (w < 5) + ";";
  let v = a[i];
  if (i > 1) v = b[j] - x;
  if (i > 3) v = v || 4;
  out += (v > 0) + "," + (v & 255) + "," + v + ";";
  return out;
}
function g_Uint8Clamped(): string {
  const a = new Uint8ClampedArray([0,255,127,5,200,3,2,1]);
  const b = new Uint8ClampedArray([0,255,127,5,200,3,2,1]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 100, -1, 1.5, NaN, -0];
  let h = 0;
  let text = "";
  for (let i = 0; i < keys.length; i++) {
    for (let j = 0; j < keys.length; j++) {
      const r = f_Uint8Clamped(a, b, keys[i], keys[j]);
      if (i < 3 && j < 3 || i === 9 || j === 10 || (i === 1 && j === 6) || (i === 11 && j === 13)) text += r + "\n";
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
    }
  }
  return text + "Uint8Clamped hash " + h;
}
console.log(g_Uint8Clamped());

function f_Int16(a: Int16Array, b: Int16Array, i: number, j: number): string {
  let out = "";
  const x = a[i];
  const y = b[j];
  const s = x + y;
  const d = x - y;
  const p = x * 3;
  const q = 5 * y + x;
  const big = x * 1048576 + y;
  out += (x < y) + "," + (x <= y) + "," + (x > y) + "," + (x >= y) + ";";
  out += (s < 10) + "," + (s >= d) + "," + (d <= p) + "," + (q > big) + "," + (y <= s) + ";";
  out += (x & y) + "," + (x | y) + "," + (x ^ y) + "," + (~x) + "," + (x >>> 16) + "," + (x >> 1) + "," + (x << 3) + "," + (x >>> 0) + "," + (s | 0) + "," + ((x + 1) | 0) + "," + (~s) + "," + (d >>> y) + ";";
  const o = x || 7;
  const o2 = x || y;
  const o3 = s || 11;
  const n = x && 9;
  const n2 = x && y;
  const n3 = s && 13;
  out += o + "," + o2 + "," + o3 + "," + n + "," + n2 + "," + n3 + ";";
  out += x + "," + y + "," + s + "," + d + "," + p + "," + q + "," + big + ";";
  out += (x === undefined) + "," + (s === undefined) + "," + (typeof x) + "," + (typeof s) + "," + (x == null) + "," + (n === undefined) + "," + (n2 === undefined) + "," + (o2 === undefined) + "," + (s !== s) + ";";
  let acc = 0;
  let trips = 0;
  for (let m = a[i]; m < b[j]; m++) {
    acc = (acc + (a[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc + "/" + trips + ";";
  let acc2 = 0;
  trips = 0;
  for (let m = a[i]; m >= b[j]; m--) {
    acc2 = (acc2 ^ (b[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc2 + "/" + trips + ";";
  let acc3 = 0;
  trips = 0;
  for (let m = x + 1; m <= y; m++) {
    acc3 = (acc3 + (a[m] | 0) + (m & 3)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc3 + "/" + trips + ";";
  let z = a[i];
  if (j > 2) z = x + 1;
  out += (z < 5) + "," + (z | 0) + "," + (z >= y) + ";";
  let w = a[i];
  if (j > 2) w = x + 1;
  out += w + "," + (w === undefined) + "," + (w < 5) + ";";
  let v = a[i];
  if (i > 1) v = b[j] - x;
  if (i > 3) v = v || 4;
  out += (v > 0) + "," + (v & 255) + "," + v + ";";
  return out;
}
function g_Int16(): string {
  const a = new Int16Array([0,-32768,32767,5,-1,3,2,1]);
  const b = new Int16Array([0,-32768,32767,5,-1,3,2,1]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 100, -1, 1.5, NaN, -0];
  let h = 0;
  let text = "";
  for (let i = 0; i < keys.length; i++) {
    for (let j = 0; j < keys.length; j++) {
      const r = f_Int16(a, b, keys[i], keys[j]);
      if (i < 3 && j < 3 || i === 9 || j === 10 || (i === 1 && j === 6) || (i === 11 && j === 13)) text += r + "\n";
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
    }
  }
  return text + "Int16 hash " + h;
}
console.log(g_Int16());

function f_Uint16(a: Uint16Array, b: Uint16Array, i: number, j: number): string {
  let out = "";
  const x = a[i];
  const y = b[j];
  const s = x + y;
  const d = x - y;
  const p = x * 3;
  const q = 5 * y + x;
  const big = x * 1048576 + y;
  out += (x < y) + "," + (x <= y) + "," + (x > y) + "," + (x >= y) + ";";
  out += (s < 10) + "," + (s >= d) + "," + (d <= p) + "," + (q > big) + "," + (y <= s) + ";";
  out += (x & y) + "," + (x | y) + "," + (x ^ y) + "," + (~x) + "," + (x >>> 16) + "," + (x >> 1) + "," + (x << 3) + "," + (x >>> 0) + "," + (s | 0) + "," + ((x + 1) | 0) + "," + (~s) + "," + (d >>> y) + ";";
  const o = x || 7;
  const o2 = x || y;
  const o3 = s || 11;
  const n = x && 9;
  const n2 = x && y;
  const n3 = s && 13;
  out += o + "," + o2 + "," + o3 + "," + n + "," + n2 + "," + n3 + ";";
  out += x + "," + y + "," + s + "," + d + "," + p + "," + q + "," + big + ";";
  out += (x === undefined) + "," + (s === undefined) + "," + (typeof x) + "," + (typeof s) + "," + (x == null) + "," + (n === undefined) + "," + (n2 === undefined) + "," + (o2 === undefined) + "," + (s !== s) + ";";
  let acc = 0;
  let trips = 0;
  for (let m = a[i]; m < b[j]; m++) {
    acc = (acc + (a[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc + "/" + trips + ";";
  let acc2 = 0;
  trips = 0;
  for (let m = a[i]; m >= b[j]; m--) {
    acc2 = (acc2 ^ (b[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc2 + "/" + trips + ";";
  let acc3 = 0;
  trips = 0;
  for (let m = x + 1; m <= y; m++) {
    acc3 = (acc3 + (a[m] | 0) + (m & 3)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc3 + "/" + trips + ";";
  let z = a[i];
  if (j > 2) z = x + 1;
  out += (z < 5) + "," + (z | 0) + "," + (z >= y) + ";";
  let w = a[i];
  if (j > 2) w = x + 1;
  out += w + "," + (w === undefined) + "," + (w < 5) + ";";
  let v = a[i];
  if (i > 1) v = b[j] - x;
  if (i > 3) v = v || 4;
  out += (v > 0) + "," + (v & 255) + "," + v + ";";
  return out;
}
function g_Uint16(): string {
  const a = new Uint16Array([0,65535,32767,5,40000,3,2,1]);
  const b = new Uint16Array([0,65535,32767,5,40000,3,2,1]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 100, -1, 1.5, NaN, -0];
  let h = 0;
  let text = "";
  for (let i = 0; i < keys.length; i++) {
    for (let j = 0; j < keys.length; j++) {
      const r = f_Uint16(a, b, keys[i], keys[j]);
      if (i < 3 && j < 3 || i === 9 || j === 10 || (i === 1 && j === 6) || (i === 11 && j === 13)) text += r + "\n";
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
    }
  }
  return text + "Uint16 hash " + h;
}
console.log(g_Uint16());

function f_Int32(a: Int32Array, b: Int32Array, i: number, j: number): string {
  let out = "";
  const x = a[i];
  const y = b[j];
  const s = x + y;
  const d = x - y;
  const p = x * 3;
  const q = 5 * y + x;
  const big = x * 1048576 + y;
  out += (x < y) + "," + (x <= y) + "," + (x > y) + "," + (x >= y) + ";";
  out += (s < 10) + "," + (s >= d) + "," + (d <= p) + "," + (q > big) + "," + (y <= s) + ";";
  out += (x & y) + "," + (x | y) + "," + (x ^ y) + "," + (~x) + "," + (x >>> 16) + "," + (x >> 1) + "," + (x << 3) + "," + (x >>> 0) + "," + (s | 0) + "," + ((x + 1) | 0) + "," + (~s) + "," + (d >>> y) + ";";
  const o = x || 7;
  const o2 = x || y;
  const o3 = s || 11;
  const n = x && 9;
  const n2 = x && y;
  const n3 = s && 13;
  out += o + "," + o2 + "," + o3 + "," + n + "," + n2 + "," + n3 + ";";
  out += x + "," + y + "," + s + "," + d + "," + p + "," + q + "," + big + ";";
  out += (x === undefined) + "," + (s === undefined) + "," + (typeof x) + "," + (typeof s) + "," + (x == null) + "," + (n === undefined) + "," + (n2 === undefined) + "," + (o2 === undefined) + "," + (s !== s) + ";";
  let acc = 0;
  let trips = 0;
  for (let m = a[i]; m < b[j]; m++) {
    acc = (acc + (a[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc + "/" + trips + ";";
  let acc2 = 0;
  trips = 0;
  for (let m = a[i]; m >= b[j]; m--) {
    acc2 = (acc2 ^ (b[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc2 + "/" + trips + ";";
  let acc3 = 0;
  trips = 0;
  for (let m = x + 1; m <= y; m++) {
    acc3 = (acc3 + (a[m] | 0) + (m & 3)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc3 + "/" + trips + ";";
  let z = a[i];
  if (j > 2) z = x + 1;
  out += (z < 5) + "," + (z | 0) + "," + (z >= y) + ";";
  let w = a[i];
  if (j > 2) w = x + 1;
  out += w + "," + (w === undefined) + "," + (w < 5) + ";";
  let v = a[i];
  if (i > 1) v = b[j] - x;
  if (i > 3) v = v || 4;
  out += (v > 0) + "," + (v & 255) + "," + v + ";";
  return out;
}
function g_Int32(): string {
  const a = new Int32Array([0,-2147483648,2147483647,5,-1,3,2,1]);
  const b = new Int32Array([0,-2147483648,2147483647,5,-1,3,2,1]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 100, -1, 1.5, NaN, -0];
  let h = 0;
  let text = "";
  for (let i = 0; i < keys.length; i++) {
    for (let j = 0; j < keys.length; j++) {
      const r = f_Int32(a, b, keys[i], keys[j]);
      if (i < 3 && j < 3 || i === 9 || j === 10 || (i === 1 && j === 6) || (i === 11 && j === 13)) text += r + "\n";
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
    }
  }
  return text + "Int32 hash " + h;
}
console.log(g_Int32());

function f_Uint32(a: Uint32Array, b: Uint32Array, i: number, j: number): string {
  let out = "";
  const x = a[i];
  const y = b[j];
  const s = x + y;
  const d = x - y;
  const p = x * 3;
  const q = 5 * y + x;
  const big = x * 1048576 + y;
  out += (x < y) + "," + (x <= y) + "," + (x > y) + "," + (x >= y) + ";";
  out += (s < 10) + "," + (s >= d) + "," + (d <= p) + "," + (q > big) + "," + (y <= s) + ";";
  out += (x & y) + "," + (x | y) + "," + (x ^ y) + "," + (~x) + "," + (x >>> 16) + "," + (x >> 1) + "," + (x << 3) + "," + (x >>> 0) + "," + (s | 0) + "," + ((x + 1) | 0) + "," + (~s) + "," + (d >>> y) + ";";
  const o = x || 7;
  const o2 = x || y;
  const o3 = s || 11;
  const n = x && 9;
  const n2 = x && y;
  const n3 = s && 13;
  out += o + "," + o2 + "," + o3 + "," + n + "," + n2 + "," + n3 + ";";
  out += x + "," + y + "," + s + "," + d + "," + p + "," + q + "," + big + ";";
  out += (x === undefined) + "," + (s === undefined) + "," + (typeof x) + "," + (typeof s) + "," + (x == null) + "," + (n === undefined) + "," + (n2 === undefined) + "," + (o2 === undefined) + "," + (s !== s) + ";";
  let acc = 0;
  let trips = 0;
  for (let m = a[i]; m < b[j]; m++) {
    acc = (acc + (a[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc + "/" + trips + ";";
  let acc2 = 0;
  trips = 0;
  for (let m = a[i]; m >= b[j]; m--) {
    acc2 = (acc2 ^ (b[m] | 0)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc2 + "/" + trips + ";";
  let acc3 = 0;
  trips = 0;
  for (let m = x + 1; m <= y; m++) {
    acc3 = (acc3 + (a[m] | 0) + (m & 3)) | 0;
    trips++;
    if (trips > 9) break;
  }
  out += acc3 + "/" + trips + ";";
  let z = a[i];
  if (j > 2) z = x + 1;
  out += (z < 5) + "," + (z | 0) + "," + (z >= y) + ";";
  let w = a[i];
  if (j > 2) w = x + 1;
  out += w + "," + (w === undefined) + "," + (w < 5) + ";";
  let v = a[i];
  if (i > 1) v = b[j] - x;
  if (i > 3) v = v || 4;
  out += (v > 0) + "," + (v & 255) + "," + v + ";";
  return out;
}
function g_Uint32(): string {
  const a = new Uint32Array([0,4294967295,2147483648,5,2147483647,3,2,1]);
  const b = new Uint32Array([0,4294967295,2147483648,5,2147483647,3,2,1]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, 7, 8, 100, -1, 1.5, NaN, -0];
  let h = 0;
  let text = "";
  for (let i = 0; i < keys.length; i++) {
    for (let j = 0; j < keys.length; j++) {
      const r = f_Uint32(a, b, keys[i], keys[j]);
      if (i < 3 && j < 3 || i === 9 || j === 10 || (i === 1 && j === 6) || (i === 11 && j === 13)) text += r + "\n";
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
    }
  }
  return text + "Uint32 hash " + h;
}
console.log(g_Uint32());
