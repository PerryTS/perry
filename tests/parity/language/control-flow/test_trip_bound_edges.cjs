// R-TRIP-BOUND edge cases: every case must print what node prints. Reads past the array give undefined (1000).
function rd(r, k) { var v = r[k]; return v === undefined ? 1000 : v; }
function bodyWritesCounter(r) {        // the inner counter is stepped in the body: more than 8 trips per entry is impossible here, but the rule refuses
  var x = 0, s = 0;
  for (var j = 0; j < 4; j++) for (var i = 0; i < 8; i++) { s += rd(r, x++); if (i === 2) i -= 2; if (s > 5000) break; }
  return s + ":" + x;
}
function sharedCounter(r) {            // inner and outer loops share one counter
  var x = 0, s = 0, i;
  for (i = 0; i < 4; i++) for (i = 0; i < 3; i++) { s += rd(r, x++); if (x > 40) return s + ":" + x; }
  return s + ":" + x;
}
function inclusive(r) {                // <= bound: 8 * 8 trips, offset 64 after
  var x = 0, s = 0;
  for (var j = 1; j <= 8; j++) for (var i = 0; i <= 7; i++) s += rd(r, x++);
  return s + ":" + x + ":" + rd(r, x);
}
function finallyContinue(r) {          // a finally runs once per iteration, also on continue
  var x = 0, s = 0;
  for (var i = 0; i < 64; i++) { try { if (i & 1) continue; s += 1; } finally { s += rd(r, x++); } }
  return s + ":" + x;
}
function switchFall(r, k) {            // a reset in a case, the nest after it; fall-through enters at the case top
  var x = 5, s = 0;
  switch (k) {
    case 0: x = 70;
    case 1: x = 0;
      for (var i = 0; i < 64; i++) s += rd(r, x++);
      break;
    default: s = -1;
  }
  return s + ":" + x;
}
function twoNests(r) {                 // two nests, each with its own reset
  var x = 0, s = 0;
  for (var i = 0; i < 32; i++) s += rd(r, x++);
  x = 10;
  for (var i = 0; i < 54; i++) s += rd(r, x++);
  return s + ":" + x;
}
function noResetBetween(r) {           // a second nest without a reset: refused, values pass 64
  var x = 0, s = 0;
  for (var i = 0; i < 40; i++) s += rd(r, x++);
  for (var i = 0; i < 40; i++) s += rd(r, x++);
  return s + ":" + x;
}
function fracStart(r) {                // a non-integer loop start: refused
  var x = 0, s = 0;
  for (var i = 0.5; i < 64; i++) s += rd(r, x++);
  return s + ":" + x;
}
function decr(r) {                     // a decrement: refused
  var x = 0, s = 0;
  for (var i = 0; i < 64; i++) { s += rd(r, x++); if (i === 10) x--; }
  return s + ":" + x;
}
function mk() { var r = new Uint8Array(64); for (var k = 0; k < 64; k++) r[k] = (k * 11) & 255; return r; }
console.log([bodyWritesCounter(mk()), sharedCounter(mk()), inclusive(mk()), finallyContinue(mk()), switchFall(mk(), 0),
  switchFall(mk(), 1), switchFall(mk(), 2), twoNests(mk()), noResetBetween(mk()), fracStart(mk()), decr(mk())].join(" "));
