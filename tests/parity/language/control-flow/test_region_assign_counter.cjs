// R-REGION-ASSIGN parity (arrays allocated in main, so the owners are proven): a `for (i = a; i < b; ++i)` indexed-owner loop whose counter is a function `var`.
function idctOut(p, out) {
  var i;
  for (i = 0; i < 64; ++i) {
    var s = 128 + ((p[i] + 8) >> 4);
    out[i] = s < 0 ? 0 : s > 255 ? 255 : s;
  }
  return i; // 64: the region's exit writes the counter
}
function emptyLoop(p, out) {
  var i = 0;
  for (i = 70; i < 64; ++i) out[i] = p[i];
  return i; // 70: the loop never runs
}
function inclusive(p, out) {
  var k;
  for (k = 1; k <= 62; k++) out[k] = p[k] & 255;
  return k; // 63
}
function sloppyMapped(i, p, out) {
  // non-strict function with `arguments`: the counter aliases arguments[0]; no region may be assumed
  for (i = 0; i < 64; ++i) out[i] = p[i] & 255;
  return arguments[0] + i;
}
function captured(p, out) {
  var i, f = function () { return i; };
  for (i = 0; i < 64; ++i) out[i] = p[i] & 127;
  return f(); // 64
}
function reused(p, out) {
  var i, t = 0;
  for (i = 0; i < 64; i++) out[i] = p[i] & 15;
  for (i = 0; i < 8; ++i) t += out[8 * i];
  for (i = 3; i < 64; ++i) out[i] = (p[i] >> 2) & 255;
  return i * 1000 + t;
}
function main() {
  const p = new Int32Array(64), o = new Uint8Array(64);
  for (let q = 0; q < 64; q++) p[q] = ((q * 37) % 91 - 45) * 17;
  // the sloppy-arguments function gets its own arrays: `arguments` holding p and o would leave their owners unproven
  const p2 = new Int32Array(64), o2 = new Uint8Array(64);
  p2.set(p);
  const r = [idctOut(p, o), o[0], o[63], emptyLoop(p, o), inclusive(p, o), sloppyMapped(5, p2, o2), captured(p, o), reused(p, o)];
  let h = 0;
  for (let q = 0; q < 64; q++) h = (h * 31 + o[q]) % 1000003;
  console.log(r.join(","), h);
}
main();
