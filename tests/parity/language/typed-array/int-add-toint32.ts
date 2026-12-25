// ToInt32 of a sum of element reads (`(a[i] + b[j]) | 0`, `>>> 0`, a store into an integer element): the sum is an
// integer below 2^53, and a miss of either operand makes the whole sum NaN, which converts to 0.

function f_Int8(a: Int8Array, b: Int8Array, i: number, j: number): string {
  const r0 = (a[i] + b[j]) | 0;
  const r1 = (a[i] - b[j]) | 0;
  const r2 = (a[i] + b[j]) >>> 0;
  const r3 = ~(a[i] - b[j]);
  const r4 = (a[i] + 5) | 0;
  const r5 = (7 - b[j]) | 0;
  const r6 = (a[i] * 3 + b[j]) | 0;
  const r7 = (a[i] + b[j] + a[j] - b[i]) | 0;
  const r8 = ((a[i] || 12) + b[j]) | 0;
  const r9 = ((a[i] && 9) - b[j]) | 0;
  const r10 = (a[i] || 12) | 0;
  const r11 = (a[i] || b[j]) >>> 1;
  const r12 = (a[i] + b[j]) & 0xfff;
  const r13 = (a[i] - b[j]) ^ (b[j] + a[i]);
  const r14 = (a[i] + 1) << (b[j] + 1);
  const r15 = (a[i] + (b[j] >>> 0)) >> 3;
  const r16 = -(a[i] + b[j]) | 0;
  const r17 = ((a[i] | 0) + (b[j] | 0)) | 0;
  const r18 = (i > j ? a[i] + b[j] : a[i] - 1) | 0;
  const r19 = Math.imul(a[i] + b[j], 3);
  const r20 = Math.clz32(a[i] + b[j]);
  const r21 = (a[i] * 1048576 + b[j]) | 0;
  const r22 = (a[i] * 1048576 * 1048576 + b[j]) | 0;
  const r23 = (a[i] * 1048576 * 1048576 * 1048576 + b[j]) | 0;
  return [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18, r19, r20, r21, r22, r23].join();
}
function s_Int8(a: Int8Array, b: Int8Array, i: number, j: number): string {
  const tInt8 = new Int8Array(8);
  const tUint8 = new Uint8Array(8);
  const tUint8Clamped = new Uint8ClampedArray(8);
  const tInt16 = new Int16Array(8);
  const tUint16 = new Uint16Array(8);
  const tInt32 = new Int32Array(8);
  const tUint32 = new Uint32Array(8);
  const x = a[j];
  tInt8[0] = a[i] + b[j];
  tInt8[1] = a[i] - b[j];
  tInt8[2] = (a[i] || 12) + b[j];
  tInt8[3] = a[i] + 300;
  tInt8[4] = x;
  tInt8[5] = x - b[j];
  tInt8[6] = a[i] && b[j];
  tInt8[7] = x + b[j] + 1;
  tUint8[0] = a[i] + b[j];
  tUint8[1] = a[i] - b[j];
  tUint8[2] = (a[i] || 12) + b[j];
  tUint8[3] = a[i] + 300;
  tUint8[4] = x;
  tUint8[5] = x - b[j];
  tUint8[6] = a[i] && b[j];
  tUint8[7] = x + b[j] + 1;
  tUint8Clamped[0] = a[i] + b[j];
  tUint8Clamped[1] = a[i] - b[j];
  tUint8Clamped[2] = (a[i] || 12) + b[j];
  tUint8Clamped[3] = a[i] + 300;
  tUint8Clamped[4] = x;
  tUint8Clamped[5] = x - b[j];
  tUint8Clamped[6] = a[i] && b[j];
  tUint8Clamped[7] = x + b[j] + 1;
  tInt16[0] = a[i] + b[j];
  tInt16[1] = a[i] - b[j];
  tInt16[2] = (a[i] || 12) + b[j];
  tInt16[3] = a[i] + 300;
  tInt16[4] = x;
  tInt16[5] = x - b[j];
  tInt16[6] = a[i] && b[j];
  tInt16[7] = x + b[j] + 1;
  tUint16[0] = a[i] + b[j];
  tUint16[1] = a[i] - b[j];
  tUint16[2] = (a[i] || 12) + b[j];
  tUint16[3] = a[i] + 300;
  tUint16[4] = x;
  tUint16[5] = x - b[j];
  tUint16[6] = a[i] && b[j];
  tUint16[7] = x + b[j] + 1;
  tInt32[0] = a[i] + b[j];
  tInt32[1] = a[i] - b[j];
  tInt32[2] = (a[i] || 12) + b[j];
  tInt32[3] = a[i] + 300;
  tInt32[4] = x;
  tInt32[5] = x - b[j];
  tInt32[6] = a[i] && b[j];
  tInt32[7] = x + b[j] + 1;
  tUint32[0] = a[i] + b[j];
  tUint32[1] = a[i] - b[j];
  tUint32[2] = (a[i] || 12) + b[j];
  tUint32[3] = a[i] + 300;
  tUint32[4] = x;
  tUint32[5] = x - b[j];
  tUint32[6] = a[i] && b[j];
  tUint32[7] = x + b[j] + 1;
  return [tInt8.join(), tUint8.join(), tUint8Clamped.join(), tInt16.join(), tUint16.join(), tInt32.join(), tUint32.join()].join("|");
}
{
  const a = new Int8Array([0,-128,127,5,-1,3]);
  const b = new Int8Array([0,-128,127,5,-1,3]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, -1, 1.5, NaN, -0];
  let h = 0;
  let g = 0;
  for (const i of keys) {
    for (const j of keys) {
      const r = f_Int8(a, b, i, j);
      const s = s_Int8(a, b, i, j);
      if (i === 1 && (j === 0 || j === 1 || j === 6) || (i === 6 && (j === 1 || j === 6))) console.log(r + "\n" + s);
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
      for (let c = 0; c < s.length; c++) g = (Math.imul(g, 31) + s.charCodeAt(c)) | 0;
    }
  }
  console.log("Int8", h, g);
}

function f_Uint8Clamped(a: Uint8ClampedArray, b: Uint8ClampedArray, i: number, j: number): string {
  const r0 = (a[i] + b[j]) | 0;
  const r1 = (a[i] - b[j]) | 0;
  const r2 = (a[i] + b[j]) >>> 0;
  const r3 = ~(a[i] - b[j]);
  const r4 = (a[i] + 5) | 0;
  const r5 = (7 - b[j]) | 0;
  const r6 = (a[i] * 3 + b[j]) | 0;
  const r7 = (a[i] + b[j] + a[j] - b[i]) | 0;
  const r8 = ((a[i] || 12) + b[j]) | 0;
  const r9 = ((a[i] && 9) - b[j]) | 0;
  const r10 = (a[i] || 12) | 0;
  const r11 = (a[i] || b[j]) >>> 1;
  const r12 = (a[i] + b[j]) & 0xfff;
  const r13 = (a[i] - b[j]) ^ (b[j] + a[i]);
  const r14 = (a[i] + 1) << (b[j] + 1);
  const r15 = (a[i] + (b[j] >>> 0)) >> 3;
  const r16 = -(a[i] + b[j]) | 0;
  const r17 = ((a[i] | 0) + (b[j] | 0)) | 0;
  const r18 = (i > j ? a[i] + b[j] : a[i] - 1) | 0;
  const r19 = Math.imul(a[i] + b[j], 3);
  const r20 = Math.clz32(a[i] + b[j]);
  const r21 = (a[i] * 1048576 + b[j]) | 0;
  const r22 = (a[i] * 1048576 * 1048576 + b[j]) | 0;
  const r23 = (a[i] * 1048576 * 1048576 * 1048576 + b[j]) | 0;
  return [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18, r19, r20, r21, r22, r23].join();
}
function s_Uint8Clamped(a: Uint8ClampedArray, b: Uint8ClampedArray, i: number, j: number): string {
  const tInt8 = new Int8Array(8);
  const tUint8 = new Uint8Array(8);
  const tUint8Clamped = new Uint8ClampedArray(8);
  const tInt16 = new Int16Array(8);
  const tUint16 = new Uint16Array(8);
  const tInt32 = new Int32Array(8);
  const tUint32 = new Uint32Array(8);
  const x = a[j];
  tInt8[0] = a[i] + b[j];
  tInt8[1] = a[i] - b[j];
  tInt8[2] = (a[i] || 12) + b[j];
  tInt8[3] = a[i] + 300;
  tInt8[4] = x;
  tInt8[5] = x - b[j];
  tInt8[6] = a[i] && b[j];
  tInt8[7] = x + b[j] + 1;
  tUint8[0] = a[i] + b[j];
  tUint8[1] = a[i] - b[j];
  tUint8[2] = (a[i] || 12) + b[j];
  tUint8[3] = a[i] + 300;
  tUint8[4] = x;
  tUint8[5] = x - b[j];
  tUint8[6] = a[i] && b[j];
  tUint8[7] = x + b[j] + 1;
  tUint8Clamped[0] = a[i] + b[j];
  tUint8Clamped[1] = a[i] - b[j];
  tUint8Clamped[2] = (a[i] || 12) + b[j];
  tUint8Clamped[3] = a[i] + 300;
  tUint8Clamped[4] = x;
  tUint8Clamped[5] = x - b[j];
  tUint8Clamped[6] = a[i] && b[j];
  tUint8Clamped[7] = x + b[j] + 1;
  tInt16[0] = a[i] + b[j];
  tInt16[1] = a[i] - b[j];
  tInt16[2] = (a[i] || 12) + b[j];
  tInt16[3] = a[i] + 300;
  tInt16[4] = x;
  tInt16[5] = x - b[j];
  tInt16[6] = a[i] && b[j];
  tInt16[7] = x + b[j] + 1;
  tUint16[0] = a[i] + b[j];
  tUint16[1] = a[i] - b[j];
  tUint16[2] = (a[i] || 12) + b[j];
  tUint16[3] = a[i] + 300;
  tUint16[4] = x;
  tUint16[5] = x - b[j];
  tUint16[6] = a[i] && b[j];
  tUint16[7] = x + b[j] + 1;
  tInt32[0] = a[i] + b[j];
  tInt32[1] = a[i] - b[j];
  tInt32[2] = (a[i] || 12) + b[j];
  tInt32[3] = a[i] + 300;
  tInt32[4] = x;
  tInt32[5] = x - b[j];
  tInt32[6] = a[i] && b[j];
  tInt32[7] = x + b[j] + 1;
  tUint32[0] = a[i] + b[j];
  tUint32[1] = a[i] - b[j];
  tUint32[2] = (a[i] || 12) + b[j];
  tUint32[3] = a[i] + 300;
  tUint32[4] = x;
  tUint32[5] = x - b[j];
  tUint32[6] = a[i] && b[j];
  tUint32[7] = x + b[j] + 1;
  return [tInt8.join(), tUint8.join(), tUint8Clamped.join(), tInt16.join(), tUint16.join(), tInt32.join(), tUint32.join()].join("|");
}
{
  const a = new Uint8ClampedArray([0,255,1,128,7,3]);
  const b = new Uint8ClampedArray([0,255,1,128,7,3]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, -1, 1.5, NaN, -0];
  let h = 0;
  let g = 0;
  for (const i of keys) {
    for (const j of keys) {
      const r = f_Uint8Clamped(a, b, i, j);
      const s = s_Uint8Clamped(a, b, i, j);
      if (i === 1 && (j === 0 || j === 1 || j === 6) || (i === 6 && (j === 1 || j === 6))) console.log(r + "\n" + s);
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
      for (let c = 0; c < s.length; c++) g = (Math.imul(g, 31) + s.charCodeAt(c)) | 0;
    }
  }
  console.log("Uint8Clamped", h, g);
}

function f_Int16(a: Int16Array, b: Int16Array, i: number, j: number): string {
  const r0 = (a[i] + b[j]) | 0;
  const r1 = (a[i] - b[j]) | 0;
  const r2 = (a[i] + b[j]) >>> 0;
  const r3 = ~(a[i] - b[j]);
  const r4 = (a[i] + 5) | 0;
  const r5 = (7 - b[j]) | 0;
  const r6 = (a[i] * 3 + b[j]) | 0;
  const r7 = (a[i] + b[j] + a[j] - b[i]) | 0;
  const r8 = ((a[i] || 12) + b[j]) | 0;
  const r9 = ((a[i] && 9) - b[j]) | 0;
  const r10 = (a[i] || 12) | 0;
  const r11 = (a[i] || b[j]) >>> 1;
  const r12 = (a[i] + b[j]) & 0xfff;
  const r13 = (a[i] - b[j]) ^ (b[j] + a[i]);
  const r14 = (a[i] + 1) << (b[j] + 1);
  const r15 = (a[i] + (b[j] >>> 0)) >> 3;
  const r16 = -(a[i] + b[j]) | 0;
  const r17 = ((a[i] | 0) + (b[j] | 0)) | 0;
  const r18 = (i > j ? a[i] + b[j] : a[i] - 1) | 0;
  const r19 = Math.imul(a[i] + b[j], 3);
  const r20 = Math.clz32(a[i] + b[j]);
  const r21 = (a[i] * 1048576 + b[j]) | 0;
  const r22 = (a[i] * 1048576 * 1048576 + b[j]) | 0;
  const r23 = (a[i] * 1048576 * 1048576 * 1048576 + b[j]) | 0;
  return [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18, r19, r20, r21, r22, r23].join();
}
function s_Int16(a: Int16Array, b: Int16Array, i: number, j: number): string {
  const tInt8 = new Int8Array(8);
  const tUint8 = new Uint8Array(8);
  const tUint8Clamped = new Uint8ClampedArray(8);
  const tInt16 = new Int16Array(8);
  const tUint16 = new Uint16Array(8);
  const tInt32 = new Int32Array(8);
  const tUint32 = new Uint32Array(8);
  const x = a[j];
  tInt8[0] = a[i] + b[j];
  tInt8[1] = a[i] - b[j];
  tInt8[2] = (a[i] || 12) + b[j];
  tInt8[3] = a[i] + 300;
  tInt8[4] = x;
  tInt8[5] = x - b[j];
  tInt8[6] = a[i] && b[j];
  tInt8[7] = x + b[j] + 1;
  tUint8[0] = a[i] + b[j];
  tUint8[1] = a[i] - b[j];
  tUint8[2] = (a[i] || 12) + b[j];
  tUint8[3] = a[i] + 300;
  tUint8[4] = x;
  tUint8[5] = x - b[j];
  tUint8[6] = a[i] && b[j];
  tUint8[7] = x + b[j] + 1;
  tUint8Clamped[0] = a[i] + b[j];
  tUint8Clamped[1] = a[i] - b[j];
  tUint8Clamped[2] = (a[i] || 12) + b[j];
  tUint8Clamped[3] = a[i] + 300;
  tUint8Clamped[4] = x;
  tUint8Clamped[5] = x - b[j];
  tUint8Clamped[6] = a[i] && b[j];
  tUint8Clamped[7] = x + b[j] + 1;
  tInt16[0] = a[i] + b[j];
  tInt16[1] = a[i] - b[j];
  tInt16[2] = (a[i] || 12) + b[j];
  tInt16[3] = a[i] + 300;
  tInt16[4] = x;
  tInt16[5] = x - b[j];
  tInt16[6] = a[i] && b[j];
  tInt16[7] = x + b[j] + 1;
  tUint16[0] = a[i] + b[j];
  tUint16[1] = a[i] - b[j];
  tUint16[2] = (a[i] || 12) + b[j];
  tUint16[3] = a[i] + 300;
  tUint16[4] = x;
  tUint16[5] = x - b[j];
  tUint16[6] = a[i] && b[j];
  tUint16[7] = x + b[j] + 1;
  tInt32[0] = a[i] + b[j];
  tInt32[1] = a[i] - b[j];
  tInt32[2] = (a[i] || 12) + b[j];
  tInt32[3] = a[i] + 300;
  tInt32[4] = x;
  tInt32[5] = x - b[j];
  tInt32[6] = a[i] && b[j];
  tInt32[7] = x + b[j] + 1;
  tUint32[0] = a[i] + b[j];
  tUint32[1] = a[i] - b[j];
  tUint32[2] = (a[i] || 12) + b[j];
  tUint32[3] = a[i] + 300;
  tUint32[4] = x;
  tUint32[5] = x - b[j];
  tUint32[6] = a[i] && b[j];
  tUint32[7] = x + b[j] + 1;
  return [tInt8.join(), tUint8.join(), tUint8Clamped.join(), tInt16.join(), tUint16.join(), tInt32.join(), tUint32.join()].join("|");
}
{
  const a = new Int16Array([0,-32768,32767,5,-1,300]);
  const b = new Int16Array([0,-32768,32767,5,-1,300]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, -1, 1.5, NaN, -0];
  let h = 0;
  let g = 0;
  for (const i of keys) {
    for (const j of keys) {
      const r = f_Int16(a, b, i, j);
      const s = s_Int16(a, b, i, j);
      if (i === 1 && (j === 0 || j === 1 || j === 6) || (i === 6 && (j === 1 || j === 6))) console.log(r + "\n" + s);
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
      for (let c = 0; c < s.length; c++) g = (Math.imul(g, 31) + s.charCodeAt(c)) | 0;
    }
  }
  console.log("Int16", h, g);
}

function f_Uint16(a: Uint16Array, b: Uint16Array, i: number, j: number): string {
  const r0 = (a[i] + b[j]) | 0;
  const r1 = (a[i] - b[j]) | 0;
  const r2 = (a[i] + b[j]) >>> 0;
  const r3 = ~(a[i] - b[j]);
  const r4 = (a[i] + 5) | 0;
  const r5 = (7 - b[j]) | 0;
  const r6 = (a[i] * 3 + b[j]) | 0;
  const r7 = (a[i] + b[j] + a[j] - b[i]) | 0;
  const r8 = ((a[i] || 12) + b[j]) | 0;
  const r9 = ((a[i] && 9) - b[j]) | 0;
  const r10 = (a[i] || 12) | 0;
  const r11 = (a[i] || b[j]) >>> 1;
  const r12 = (a[i] + b[j]) & 0xfff;
  const r13 = (a[i] - b[j]) ^ (b[j] + a[i]);
  const r14 = (a[i] + 1) << (b[j] + 1);
  const r15 = (a[i] + (b[j] >>> 0)) >> 3;
  const r16 = -(a[i] + b[j]) | 0;
  const r17 = ((a[i] | 0) + (b[j] | 0)) | 0;
  const r18 = (i > j ? a[i] + b[j] : a[i] - 1) | 0;
  const r19 = Math.imul(a[i] + b[j], 3);
  const r20 = Math.clz32(a[i] + b[j]);
  const r21 = (a[i] * 1048576 + b[j]) | 0;
  const r22 = (a[i] * 1048576 * 1048576 + b[j]) | 0;
  const r23 = (a[i] * 1048576 * 1048576 * 1048576 + b[j]) | 0;
  return [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18, r19, r20, r21, r22, r23].join();
}
function s_Uint16(a: Uint16Array, b: Uint16Array, i: number, j: number): string {
  const tInt8 = new Int8Array(8);
  const tUint8 = new Uint8Array(8);
  const tUint8Clamped = new Uint8ClampedArray(8);
  const tInt16 = new Int16Array(8);
  const tUint16 = new Uint16Array(8);
  const tInt32 = new Int32Array(8);
  const tUint32 = new Uint32Array(8);
  const x = a[j];
  tInt8[0] = a[i] + b[j];
  tInt8[1] = a[i] - b[j];
  tInt8[2] = (a[i] || 12) + b[j];
  tInt8[3] = a[i] + 300;
  tInt8[4] = x;
  tInt8[5] = x - b[j];
  tInt8[6] = a[i] && b[j];
  tInt8[7] = x + b[j] + 1;
  tUint8[0] = a[i] + b[j];
  tUint8[1] = a[i] - b[j];
  tUint8[2] = (a[i] || 12) + b[j];
  tUint8[3] = a[i] + 300;
  tUint8[4] = x;
  tUint8[5] = x - b[j];
  tUint8[6] = a[i] && b[j];
  tUint8[7] = x + b[j] + 1;
  tUint8Clamped[0] = a[i] + b[j];
  tUint8Clamped[1] = a[i] - b[j];
  tUint8Clamped[2] = (a[i] || 12) + b[j];
  tUint8Clamped[3] = a[i] + 300;
  tUint8Clamped[4] = x;
  tUint8Clamped[5] = x - b[j];
  tUint8Clamped[6] = a[i] && b[j];
  tUint8Clamped[7] = x + b[j] + 1;
  tInt16[0] = a[i] + b[j];
  tInt16[1] = a[i] - b[j];
  tInt16[2] = (a[i] || 12) + b[j];
  tInt16[3] = a[i] + 300;
  tInt16[4] = x;
  tInt16[5] = x - b[j];
  tInt16[6] = a[i] && b[j];
  tInt16[7] = x + b[j] + 1;
  tUint16[0] = a[i] + b[j];
  tUint16[1] = a[i] - b[j];
  tUint16[2] = (a[i] || 12) + b[j];
  tUint16[3] = a[i] + 300;
  tUint16[4] = x;
  tUint16[5] = x - b[j];
  tUint16[6] = a[i] && b[j];
  tUint16[7] = x + b[j] + 1;
  tInt32[0] = a[i] + b[j];
  tInt32[1] = a[i] - b[j];
  tInt32[2] = (a[i] || 12) + b[j];
  tInt32[3] = a[i] + 300;
  tInt32[4] = x;
  tInt32[5] = x - b[j];
  tInt32[6] = a[i] && b[j];
  tInt32[7] = x + b[j] + 1;
  tUint32[0] = a[i] + b[j];
  tUint32[1] = a[i] - b[j];
  tUint32[2] = (a[i] || 12) + b[j];
  tUint32[3] = a[i] + 300;
  tUint32[4] = x;
  tUint32[5] = x - b[j];
  tUint32[6] = a[i] && b[j];
  tUint32[7] = x + b[j] + 1;
  return [tInt8.join(), tUint8.join(), tUint8Clamped.join(), tInt16.join(), tUint16.join(), tInt32.join(), tUint32.join()].join("|");
}
{
  const a = new Uint16Array([0,65535,1,32768,7,300]);
  const b = new Uint16Array([0,65535,1,32768,7,300]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, -1, 1.5, NaN, -0];
  let h = 0;
  let g = 0;
  for (const i of keys) {
    for (const j of keys) {
      const r = f_Uint16(a, b, i, j);
      const s = s_Uint16(a, b, i, j);
      if (i === 1 && (j === 0 || j === 1 || j === 6) || (i === 6 && (j === 1 || j === 6))) console.log(r + "\n" + s);
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
      for (let c = 0; c < s.length; c++) g = (Math.imul(g, 31) + s.charCodeAt(c)) | 0;
    }
  }
  console.log("Uint16", h, g);
}

function f_Int32(a: Int32Array, b: Int32Array, i: number, j: number): string {
  const r0 = (a[i] + b[j]) | 0;
  const r1 = (a[i] - b[j]) | 0;
  const r2 = (a[i] + b[j]) >>> 0;
  const r3 = ~(a[i] - b[j]);
  const r4 = (a[i] + 5) | 0;
  const r5 = (7 - b[j]) | 0;
  const r6 = (a[i] * 3 + b[j]) | 0;
  const r7 = (a[i] + b[j] + a[j] - b[i]) | 0;
  const r8 = ((a[i] || 12) + b[j]) | 0;
  const r9 = ((a[i] && 9) - b[j]) | 0;
  const r10 = (a[i] || 12) | 0;
  const r11 = (a[i] || b[j]) >>> 1;
  const r12 = (a[i] + b[j]) & 0xfff;
  const r13 = (a[i] - b[j]) ^ (b[j] + a[i]);
  const r14 = (a[i] + 1) << (b[j] + 1);
  const r15 = (a[i] + (b[j] >>> 0)) >> 3;
  const r16 = -(a[i] + b[j]) | 0;
  const r17 = ((a[i] | 0) + (b[j] | 0)) | 0;
  const r18 = (i > j ? a[i] + b[j] : a[i] - 1) | 0;
  const r19 = Math.imul(a[i] + b[j], 3);
  const r20 = Math.clz32(a[i] + b[j]);
  const r21 = (a[i] * 1048576 + b[j]) | 0;
  const r22 = (a[i] * 1048576 * 1048576 + b[j]) | 0;
  const r23 = (a[i] * 1048576 * 1048576 * 1048576 + b[j]) | 0;
  return [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18, r19, r20, r21, r22, r23].join();
}
function s_Int32(a: Int32Array, b: Int32Array, i: number, j: number): string {
  const tInt8 = new Int8Array(8);
  const tUint8 = new Uint8Array(8);
  const tUint8Clamped = new Uint8ClampedArray(8);
  const tInt16 = new Int16Array(8);
  const tUint16 = new Uint16Array(8);
  const tInt32 = new Int32Array(8);
  const tUint32 = new Uint32Array(8);
  const x = a[j];
  tInt8[0] = a[i] + b[j];
  tInt8[1] = a[i] - b[j];
  tInt8[2] = (a[i] || 12) + b[j];
  tInt8[3] = a[i] + 300;
  tInt8[4] = x;
  tInt8[5] = x - b[j];
  tInt8[6] = a[i] && b[j];
  tInt8[7] = x + b[j] + 1;
  tUint8[0] = a[i] + b[j];
  tUint8[1] = a[i] - b[j];
  tUint8[2] = (a[i] || 12) + b[j];
  tUint8[3] = a[i] + 300;
  tUint8[4] = x;
  tUint8[5] = x - b[j];
  tUint8[6] = a[i] && b[j];
  tUint8[7] = x + b[j] + 1;
  tUint8Clamped[0] = a[i] + b[j];
  tUint8Clamped[1] = a[i] - b[j];
  tUint8Clamped[2] = (a[i] || 12) + b[j];
  tUint8Clamped[3] = a[i] + 300;
  tUint8Clamped[4] = x;
  tUint8Clamped[5] = x - b[j];
  tUint8Clamped[6] = a[i] && b[j];
  tUint8Clamped[7] = x + b[j] + 1;
  tInt16[0] = a[i] + b[j];
  tInt16[1] = a[i] - b[j];
  tInt16[2] = (a[i] || 12) + b[j];
  tInt16[3] = a[i] + 300;
  tInt16[4] = x;
  tInt16[5] = x - b[j];
  tInt16[6] = a[i] && b[j];
  tInt16[7] = x + b[j] + 1;
  tUint16[0] = a[i] + b[j];
  tUint16[1] = a[i] - b[j];
  tUint16[2] = (a[i] || 12) + b[j];
  tUint16[3] = a[i] + 300;
  tUint16[4] = x;
  tUint16[5] = x - b[j];
  tUint16[6] = a[i] && b[j];
  tUint16[7] = x + b[j] + 1;
  tInt32[0] = a[i] + b[j];
  tInt32[1] = a[i] - b[j];
  tInt32[2] = (a[i] || 12) + b[j];
  tInt32[3] = a[i] + 300;
  tInt32[4] = x;
  tInt32[5] = x - b[j];
  tInt32[6] = a[i] && b[j];
  tInt32[7] = x + b[j] + 1;
  tUint32[0] = a[i] + b[j];
  tUint32[1] = a[i] - b[j];
  tUint32[2] = (a[i] || 12) + b[j];
  tUint32[3] = a[i] + 300;
  tUint32[4] = x;
  tUint32[5] = x - b[j];
  tUint32[6] = a[i] && b[j];
  tUint32[7] = x + b[j] + 1;
  return [tInt8.join(), tUint8.join(), tUint8Clamped.join(), tInt16.join(), tUint16.join(), tInt32.join(), tUint32.join()].join("|");
}
{
  const a = new Int32Array([0,-2147483648,2147483647,5,-1,70000]);
  const b = new Int32Array([0,-2147483648,2147483647,5,-1,70000]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, -1, 1.5, NaN, -0];
  let h = 0;
  let g = 0;
  for (const i of keys) {
    for (const j of keys) {
      const r = f_Int32(a, b, i, j);
      const s = s_Int32(a, b, i, j);
      if (i === 1 && (j === 0 || j === 1 || j === 6) || (i === 6 && (j === 1 || j === 6))) console.log(r + "\n" + s);
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
      for (let c = 0; c < s.length; c++) g = (Math.imul(g, 31) + s.charCodeAt(c)) | 0;
    }
  }
  console.log("Int32", h, g);
}

function f_Uint32(a: Uint32Array, b: Uint32Array, i: number, j: number): string {
  const r0 = (a[i] + b[j]) | 0;
  const r1 = (a[i] - b[j]) | 0;
  const r2 = (a[i] + b[j]) >>> 0;
  const r3 = ~(a[i] - b[j]);
  const r4 = (a[i] + 5) | 0;
  const r5 = (7 - b[j]) | 0;
  const r6 = (a[i] * 3 + b[j]) | 0;
  const r7 = (a[i] + b[j] + a[j] - b[i]) | 0;
  const r8 = ((a[i] || 12) + b[j]) | 0;
  const r9 = ((a[i] && 9) - b[j]) | 0;
  const r10 = (a[i] || 12) | 0;
  const r11 = (a[i] || b[j]) >>> 1;
  const r12 = (a[i] + b[j]) & 0xfff;
  const r13 = (a[i] - b[j]) ^ (b[j] + a[i]);
  const r14 = (a[i] + 1) << (b[j] + 1);
  const r15 = (a[i] + (b[j] >>> 0)) >> 3;
  const r16 = -(a[i] + b[j]) | 0;
  const r17 = ((a[i] | 0) + (b[j] | 0)) | 0;
  const r18 = (i > j ? a[i] + b[j] : a[i] - 1) | 0;
  const r19 = Math.imul(a[i] + b[j], 3);
  const r20 = Math.clz32(a[i] + b[j]);
  const r21 = (a[i] * 1048576 + b[j]) | 0;
  const r22 = (a[i] * 1048576 * 1048576 + b[j]) | 0;
  const r23 = (a[i] * 1048576 * 1048576 * 1048576 + b[j]) | 0;
  return [r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14, r15, r16, r17, r18, r19, r20, r21, r22, r23].join();
}
function s_Uint32(a: Uint32Array, b: Uint32Array, i: number, j: number): string {
  const tInt8 = new Int8Array(8);
  const tUint8 = new Uint8Array(8);
  const tUint8Clamped = new Uint8ClampedArray(8);
  const tInt16 = new Int16Array(8);
  const tUint16 = new Uint16Array(8);
  const tInt32 = new Int32Array(8);
  const tUint32 = new Uint32Array(8);
  const x = a[j];
  tInt8[0] = a[i] + b[j];
  tInt8[1] = a[i] - b[j];
  tInt8[2] = (a[i] || 12) + b[j];
  tInt8[3] = a[i] + 300;
  tInt8[4] = x;
  tInt8[5] = x - b[j];
  tInt8[6] = a[i] && b[j];
  tInt8[7] = x + b[j] + 1;
  tUint8[0] = a[i] + b[j];
  tUint8[1] = a[i] - b[j];
  tUint8[2] = (a[i] || 12) + b[j];
  tUint8[3] = a[i] + 300;
  tUint8[4] = x;
  tUint8[5] = x - b[j];
  tUint8[6] = a[i] && b[j];
  tUint8[7] = x + b[j] + 1;
  tUint8Clamped[0] = a[i] + b[j];
  tUint8Clamped[1] = a[i] - b[j];
  tUint8Clamped[2] = (a[i] || 12) + b[j];
  tUint8Clamped[3] = a[i] + 300;
  tUint8Clamped[4] = x;
  tUint8Clamped[5] = x - b[j];
  tUint8Clamped[6] = a[i] && b[j];
  tUint8Clamped[7] = x + b[j] + 1;
  tInt16[0] = a[i] + b[j];
  tInt16[1] = a[i] - b[j];
  tInt16[2] = (a[i] || 12) + b[j];
  tInt16[3] = a[i] + 300;
  tInt16[4] = x;
  tInt16[5] = x - b[j];
  tInt16[6] = a[i] && b[j];
  tInt16[7] = x + b[j] + 1;
  tUint16[0] = a[i] + b[j];
  tUint16[1] = a[i] - b[j];
  tUint16[2] = (a[i] || 12) + b[j];
  tUint16[3] = a[i] + 300;
  tUint16[4] = x;
  tUint16[5] = x - b[j];
  tUint16[6] = a[i] && b[j];
  tUint16[7] = x + b[j] + 1;
  tInt32[0] = a[i] + b[j];
  tInt32[1] = a[i] - b[j];
  tInt32[2] = (a[i] || 12) + b[j];
  tInt32[3] = a[i] + 300;
  tInt32[4] = x;
  tInt32[5] = x - b[j];
  tInt32[6] = a[i] && b[j];
  tInt32[7] = x + b[j] + 1;
  tUint32[0] = a[i] + b[j];
  tUint32[1] = a[i] - b[j];
  tUint32[2] = (a[i] || 12) + b[j];
  tUint32[3] = a[i] + 300;
  tUint32[4] = x;
  tUint32[5] = x - b[j];
  tUint32[6] = a[i] && b[j];
  tUint32[7] = x + b[j] + 1;
  return [tInt8.join(), tUint8.join(), tUint8Clamped.join(), tInt16.join(), tUint16.join(), tInt32.join(), tUint32.join()].join("|");
}
{
  const a = new Uint32Array([0,4294967295,2147483648,5,2147483647,70000]);
  const b = new Uint32Array([0,4294967295,2147483648,5,2147483647,70000]);
  b.reverse();
  const keys = [0, 1, 2, 3, 4, 5, 6, -1, 1.5, NaN, -0];
  let h = 0;
  let g = 0;
  for (const i of keys) {
    for (const j of keys) {
      const r = f_Uint32(a, b, i, j);
      const s = s_Uint32(a, b, i, j);
      if (i === 1 && (j === 0 || j === 1 || j === 6) || (i === 6 && (j === 1 || j === 6))) console.log(r + "\n" + s);
      for (let c = 0; c < r.length; c++) h = (Math.imul(h, 31) + r.charCodeAt(c)) | 0;
      for (let c = 0; c < s.length; c++) g = (Math.imul(g, 31) + s.charCodeAt(c)) | 0;
    }
  }
  console.log("Uint32", h, g);
}

// Order, throws, strings and BigInts.
function order(a: Uint16Array, k: number): string {
  const r = (a[k++] - a[k++] + a[k++]) | 0;
  return r + "/" + k;
}
const seq = new Uint16Array([10, 200, 3000, 40000]);
console.log(order(seq, 0), order(seq, 1), order(seq, 2), order(seq, -1));
function any(a: Uint16Array, i: number, v: any): string {
  try {
    return String((a[i] + v) | 0) + "," + String((v - a[i]) >>> 0);
  } catch (e) {
    return (e as Error).name;
  }
}
for (const v of [1, 1.75, "5", "x", null, undefined, true, 4294967296, 1e300, -0, 5n, { valueOf: () => 9 }]) console.log(any(seq, 1, v), any(seq, 9, v));
function wide(a: BigInt64Array, i: number): string {
  try {
    return String((a[i] + 1n) | 0n);
  } catch (e) {
    return (e as Error).name;
  }
}
const wide64 = new BigInt64Array([5n, -7n]);
console.log(wide(wide64, 0), wide(wide64, 1), wide(wide64, 2));
function nullish(a: Uint8Array | null, b: Uint8Array, i: number): string {
  try {
    return String((b[i] + a![i]) | 0);
  } catch (e) {
    return (e as Error).name;
  }
}
console.log(nullish(new Uint8Array([4]), new Uint8Array([5]), 0), nullish(null, new Uint8Array([5]), 0));
function floats(a: Float64Array, i: number, j: number): string {
  return ((a[i] + a[j]) | 0) + "," + ((a[i] - a[j]) >>> 0);
}
const fl = new Float64Array([1.75, -2.5, 4294967297, NaN]);
console.log(floats(fl, 0, 1), floats(fl, 1, 2), floats(fl, 2, 2), floats(fl, 3, 0), floats(fl, 0, 9));
// A buffer that shrinks under the views, then a detached one.
const shared = new ArrayBuffer(16, { maxByteLength: 32 });
const view = new Uint16Array(shared);
for (let i = 0; i < 8; i++) view[i] = 60000 + i;
const out = new Uint8ClampedArray(3);
function shrink(a: Uint16Array, i: number, j: number): string {
  out[0] = a[i] - a[j];
  out[1] = a[i] + a[j];
  out[2] = a[j] - a[i];
  return ((a[i] + a[j]) | 0) + "," + out.join();
}
console.log(shrink(view, 1, 6));
shared.resize(4);
console.log(shrink(view, 1, 6), shrink(view, 0, 1));
const gone = shared.transfer();
console.log(shrink(view, 0, 1), gone.byteLength);

// `||` over a sum that missed: NaN is falsy whatever the integer beside the bit is.
function orMiss(a: Int16Array, b: Uint8Array, i: number, j: number): string {
  const r0 = (((a[i] + 5) || 12) + b[j]) | 0;
  const r1 = ((a[i] - b[j] - 7) || 40) >>> 0;
  const r2 = ((a[i] * 3 + 1) || b[j]) & 0xff;
  return r0 + "," + r1 + "," + r2;
}
const small = new Int16Array([-5, 0, 9]);
const bytes = new Uint8Array([2, 1, 0, 7]);
for (const i of [0, 1, 2, 3, -1]) console.log(orMiss(small, bytes, i, 0), orMiss(small, bytes, i, 3), orMiss(small, bytes, i, 9));
// Bitwise nodes over a read whose own key is a read: an int32 whatever the inner read gives.
function keyed(a: Int16Array, b: Uint8Array, n: number): string {
  let acc = 0;
  let cnt = 0;
  let s = "";
  for (let i = 0; i < n; i++) {
    const c = b[i];
    acc |= a[c] << cnt;
    cnt += b[c];
    const lo = a[c] | 0;
    const x = (((a[b[i]] | 0) || 12) + (b[i + 1] | 0)) | 0;
    const y = ((a[c] >>> c) + (a[c] ^ c)) | 0;
    s += [acc, cnt, lo, x, y, ~a[c], (a[c] & c) + 1, (a[c] | 0) < c].join() + ";";
  }
  return s;
}
console.log(keyed(small, bytes, 4));
console.log(keyed(small, bytes, 6));
// The same over tables of unproven kind, as a bit writer has them.
function bits(rev: any, len: any, b: Uint8Array, n: number): string {
  let buf = 0;
  let cnt = 0;
  let s = "";
  for (let i = 0; i < n; i++) {
    const c = b[i];
    buf |= rev[c] << cnt;
    cnt += len[c];
    const x = rev[c] << c;
    const y = ((rev[c] << c) + b[i + 1]) | 0;
    const z = (((rev[c] | 0) || 12) + b[i]) | 0;
    s += [buf, cnt, x, y, z, rev[c] >>> c, "5" | (c as any), (rev[c] ^ c) < c].join() + ";";
  }
  return s;
}
console.log(bits(small, bytes, bytes, 6));
console.log(bits([1, "7", 2.5, null, undefined], [1, 2, 3], bytes, 5));
try {
  console.log(bits([1, 5n, 2n], [1, 2, 3], bytes, 5));
} catch (e) {
  console.log((e as Error).name);
}
