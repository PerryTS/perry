// R-TRIP-BOUND parity: a counter reset to a literal, stepped only inside a constant-trip nest, used as a key.
function copy(r, out) {                // the jpeg copy loop: offset in [0,64], postfix key in [0,63]
  var offset = 0, i, j, s = 0;
  for (j = 0; j < 8; j++) for (i = 0; i < 8; i++) out[j * 8 + i] = r[offset++];
  s += (r[offset] === undefined) ? 1000 : r[offset];          // offset is 64 after the nest
  return s + ":" + offset + ":" + out[63];
}
function prefix(r) {                   // ++offset reaches 64 inside the nest: r[64] is undefined
  var offset = 0, s = 0;
  for (var j = 0; j < 8; j++) for (var i = 0; i < 8; i++) { var v = r[++offset]; s += v === undefined ? 1000 : v; }
  return s;
}
function resetInBranch(r, c) {         // the reset is in a branch, not a sibling of the nest: no bound
  var offset = 0, s = 0;
  for (var t = 0; t < 3; t++) {
    if (c && t === 0) offset = 0;
    for (var i = 0; i < 40; i++) { var v = r[offset++]; s += v === undefined ? 1000 : v; }
  }
  return s + ":" + offset;
}
function stepTwo(r) {                  // x += 2: bound 2 * 32
  var offset = 0, s = 0;
  for (var i = 0; i < 32; i++) { s += r[offset]; offset += 2; }
  return s + ":" + offset;
}
function breakContinue(r) {            // break and continue only cut iterations short
  var offset = 0, s = 0;
  outer: for (var j = 0; j < 8; j++) {
    for (var i = 0; i < 8; i++) {
      if (i === 6) continue outer;
      if (j === 7 && i === 2) break outer;
      s += r[offset++];
    }
  }
  return s + ":" + offset;
}
function retry(r) {                    // try re-entry: the reset is before the while, the nest inside the try
  var offset = 0, s = 0, n = 0;
  while (n < 3) {
    try {
      for (var i = 0; i < 64; i++) { var v = r[offset++]; s += v === undefined ? 1000 : v; if (i === 50 && n < 2) throw 0; }
      n = 3;
    } catch (e) { n++; }
  }
  return s + ":" + offset;
}
function captured(r) {                 // a closure steps the counter outside the nest
  var offset = 0, s = 0;
  var skip = function () { offset += 10; };
  for (var i = 0; i < 64; i++) { if (i % 16 === 0) skip(); var v = r[offset++]; s += v === undefined ? 1000 : v; }
  return s + ":" + offset;
}
function* gen(r) {                     // a yield inside the nest: the resumed iteration continues the count
  var offset = 0;
  for (var j = 0; j < 8; j++) for (var i = 0; i < 8; i++) yield r[offset++];
  yield offset;
}
function mk() { var r = new Uint8Array(64); for (var k = 0; k < 64; k++) r[k] = (k * 13) & 255; return r; }
var gs = 0; for (var v of gen(mk())) gs += v;
console.log([copy(mk(), new Uint8Array(64)), prefix(mk()), resetInBranch(mk(), true), resetInBranch(mk(), false),
  stepTwo(mk()), breakContinue(mk()), retry(mk()), captured(mk()), gs].join(" "));
