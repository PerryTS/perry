// R-WEB-DERIVED parity: a local written once per iteration, then read as a typed-array key.
// Every case must print what node prints; the reads that go past the array give undefined.
function idct(p) {                      // the jpeg shape: row = 8 * i, keys k + row
  var i, row, s = 0;
  for (i = 0; i < 8; ++i) {
    var row = 8 * i;
    if (p[1 + row] == 0 && p[7 + row] == 0) { p[0 + row] = p[0 + row] * 2; continue; }
    s += p[0 + row] + p[7 + row];
    p[7 + row] = s & 255;
  }
  return s + ":" + p[63];
}
function laterWrite(p, c) {            // a write in a branch after the def: reads after the if see both values
  var s = 0;
  for (var i = 0; i < 8; i++) {
    var row = 8 * i;
    if (c && i === 5) row = 100;
    s += (p[row] === undefined) ? 1000 : p[row];
  }
  return s;
}
function readBeforeDef(p) {            // the read at the top of an iteration sees the previous iteration's def
  var row = 70, s = 0;
  for (var i = 0; i < 8; i++) {
    s += (p[row] === undefined) ? 1000 : p[row];
    row = 8 * i;
  }
  return s;
}
function closureWrite(p) {             // a closure writes the local between the def and the read
  var row, s = 0;
  function bump() { row += 64; }
  for (var i = 0; i < 8; i++) {
    row = 8 * i;
    if (i & 1) bump();
    s += (p[row] === undefined) ? 1000 : p[row];
  }
  return s;
}
function mapped(a) {                   // sloppy mapped arguments: arguments[0] writes the parameter
  var p = new Int32Array(64).fill(3), s = 0;
  for (var i = 0; i < 8; i++) {
    a = 8 * i;
    if (i === 3) arguments[0] = 99;
    s += (p[a] === undefined) ? 1000 : p[a];
  }
  return s;
}
function viaEval(p) {                  // direct eval writes the local
  var s = 0;
  for (var i = 0; i < 8; i++) {
    var row = 8 * i;
    if (i === 2) eval("row = 200");
    s += (p[row] === undefined) ? 1000 : p[row];
  }
  return s;
}
function viaTry(p) {                   // a write in a try block that throws still happened
  var s = 0;
  for (var i = 0; i < 8; i++) {
    var row = 8 * i;
    try { if (i === 6) { row = 300; throw new Error("x"); } } catch (e) { s += 1; }
    s += (p[row] === undefined) ? 1000 : p[row];
  }
  return s;
}
function* gen(p) {                     // the def survives a yield; the resumed read sees it
  for (var i = 0; i < 8; i++) {
    var row = 8 * i;
    var got = yield row;
    if (got) row = got;
    yield (p[row] === undefined) ? -1 : p[row];
  }
}
function mk() { var p = new Int32Array(64); for (var k = 0; k < 64; k++) p[k] = (k * 7) % 5; return p; }
var out = [idct(mk()), laterWrite(mk(), true), laterWrite(mk(), false), readBeforeDef(mk()), closureWrite(mk()),
  mapped(0), viaEval(mk()), viaTry(mk())];
var g = gen(mk()), gs = 0, r = g.next();
while (!r.done) { r = g.next(r.value === 40 ? 500 : undefined); if (!r.done) gs += r.value; r = g.next(); }
out.push(gs);
console.log(out.join(" "));
