// Plain-JS element stores (PutValue form) for R-TA-STORE-LANE: the jpeg-js
// copyToImageData shape (vars shared between switch arms), `| 0` and bitwise
// chains from reads of other typed arrays, out-of-bounds reads (undefined),
// and every edge value, into Uint8Array, Uint8ClampedArray and Int8Array.
const show = (t) => Array.from(t, (v) => (Object.is(v, -0) ? "-0" : String(v))).join(",");

export function copyLike(mode, clamped) {
  var n = 5;
  var data = new Uint8Array(n * 3);
  for (var k = 0; k < data.length; k++) data[k] = (k * 53) & 255;
  var out = clamped ? new Uint8ClampedArray(n * 4 + 2) : new Uint8Array(n * 4 + 2);
  var i = 0, j = 0, x, R, G, B;
  switch (mode) {
    case 1:
      for (x = 0; x < n + 1; x++) {
        R = data[i++] | 0;
        G = data[i++] | 0;
        B = data[i++] | 0;
        out[j++] = R | 0;
        out[j++] = G;
        out[j++] = B ^ 1;
        out[j++] = 255;
      }
      break;
    case 3:
      for (x = 0; x < n + 1; x++) {
        R = data[i++];
        G = data[i++];
        B = data[i++];
        out[j++] = R;
        out[j++] = G;
        out[j++] = B;
        out[j++] = 255;
      }
      break;
    case 4:
      for (x = 0; x < n; x++) {
        R = 255 - (data[i++] * 1.37 + 0.5);
        G = 255 - data[i++] / 3;
        B = data[i++] * 2.5 - 100;
        out[j++] = R;
        out[j++] = G;
        out[j++] = B;
        out[j++] = 255;
      }
      break;
  }
  return "copy" + mode + (clamped ? "c" : "u") + ": " + show(out);
}

export function chains() {
  var n = 9;
  var s16 = new Int16Array(n), w = new Int32Array(n), b = new Uint8Array(n);
  for (var i = 0; i < n; i++) { s16[i] = (i * 7919) % 1000 - 500; w[i] = (i * 2654435761) | 0; b[i] = (i * 37) & 255; }
  var u8 = new Uint8Array(n), c8 = new Uint8ClampedArray(n), i8 = new Int8Array(n), u16 = new Uint16Array(n);
  var lines = [];
  for (var i = 0; i < n; i++) {
    u8[i] = s16[i] | 0;
    c8[i] = (s16[i] | 0) + (b[i] | 0);
    i8[i] = w[i] >> 3;
    u16[i] = w[i] & 0x1ffff;
  }
  lines.push("chains1: " + show(u8) + " / " + show(c8) + " / " + show(i8) + " / " + show(u16));
  for (var i = 0; i < n; i++) {
    u8[i] = w[i] | 0;
    c8[i] = w[i] | 0;
    i8[i] = Math.imul(w[i], 7);
    u16[i] = b[i + 5] | 0;
  }
  lines.push("chains2: " + show(u8) + " / " + show(c8) + " / " + show(i8) + " / " + show(u16));
  for (var i = 0; i < n; i++) {
    u8[i] = b[i + 4] + 1;
    c8[i] = b[i + 4] - 300;
    i8[i] = b[i + 4];
  }
  lines.push("oob: " + show(u8) + " / " + show(c8) + " / " + show(i8));
  return lines.join("\n");
}

export function edges() {
  var src = [NaN, -0, 255.5, 256, -1, Infinity, -Infinity, 0.5, 1.5, 2.5, 254.5, 4294967295, -2147483649, undefined, null, "7", true];
  var u8 = new Uint8Array(src.length), c8 = new Uint8ClampedArray(src.length);
  for (var i = 0; i < src.length; i++) { u8[i] = src[i]; c8[i] = src[i]; }
  var v = [];
  for (var i = 0; i < 3; i++) v.push(u8[i] = (src[i + 2] | 0) + 0.25 * 0);
  return "edges: " + show(u8) + " / " + show(c8) + " / " + v.join(",");
}
