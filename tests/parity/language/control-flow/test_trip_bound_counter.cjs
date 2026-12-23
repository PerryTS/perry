// R-TRIP-BOUND parity: a counter reset before a constant-trip nest and stepped once per inner iteration.
function copy(r, lines, blocks) {
  var i, j, sum = 0, last = -1;
  for (var b = 0; b < blocks; b++) {
    var offset = 0;
    for (j = 0; j < 8; j++)
      for (i = 0; i < 8; i++) lines[j][b * 8 + i] = r[offset++];
    last = offset; // 64
  }
  return last;
}
function noReset(r, blocks) {
  // reset outside the outer non-constant loop: no bound; values pass 64 and read undefined
  var offset = 0, s = 0;
  for (var b = 0; b < blocks; b++)
    for (var j = 0; j < 8; j++)
      for (var i = 0; i < 8; i++) { var v = r[offset++]; s += v === undefined ? 1 : 0; }
  return offset * 1000 + s;
}
function throwReenter(r) {
  // a throw out of the nest and a retry without the reset: the counter passes 64
  var offset = 0, tries = 0;
  while (tries < 3) {
    try {
      for (var j = 0; j < 8; j++)
        for (var i = 0; i < 8; i++) { offset++; if (j === 7 && i === 7 && tries < 2) throw 0; }
      break;
    } catch (e) { tries++; }
  }
  return offset; // 192
}
function closureStep(r) {
  var offset = 0, bump = function () { offset += 100; };
  for (var j = 0; j < 8; j++) { for (var i = 0; i < 8; i++) offset++; bump(); }
  return offset; // 864
}
function labeled(r) {
  var offset = 0;
  outer: for (var j = 0; j < 8; j++)
    for (var i = 0; i < 8; i++) { offset++; if (i === 3) continue outer; }
  return offset; // 32
}
var r = new Uint8Array(64); for (var k = 0; k < 64; k++) r[k] = (k * 7) & 255;
var lines = []; for (var k = 0; k < 8; k++) lines.push(new Uint8Array(32));
var h = 0; var c = copy(r, lines, 4);
for (var k = 0; k < 8; k++) for (var m = 0; m < 32; m++) h = (h * 31 + lines[k][m]) % 1000003;
console.log(c, h, noReset(r, 3), throwReenter(r), closureStep(r), labeled(r));
