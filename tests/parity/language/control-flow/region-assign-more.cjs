// R-REGION-ASSIGN parity, more shapes (typed arrays allocated in main, so the owners are proven): `for (i = a; i < b; ++i)` indexed loops over typed arrays.
function after(p, out) {
  var i;
  for (i = 0; i < 64; ++i) out[i] = p[i] & 255;
  return i * 2 + 1; // 129: the counter is used after the loop
}
function startsAtEnd(p, out) {
  var i = -1;
  for (i = 64; i < 64; ++i) out[i] = p[i] & 255;
  return i; // 64: the loop never runs
}
function brk(p, out) {
  var i;
  for (i = 0; i < 64; ++i) {
    if (p[i] > 600) break;
    out[i] = p[i] & 255;
  }
  return i;
}
function cont(p, out) {
  var i, n = 0;
  for (i = 0; i < 64; ++i) {
    if (p[i] & 1) continue;
    out[i] = 1;
    n++;
  }
  return i * 100 + n;
}
function ret(p, out) {
  var i;
  for (i = 0; i < 64; ++i) {
    if (p[i] === 3 * 17) return -i;
    out[i] = 2;
  }
  return i;
}
function closures(p, out) {
  var i, fs = [];
  for (i = 0; i < 64; ++i) {
    out[i] = p[i] & 63;
    if (i % 16 === 0) fs.push(function () { return i; });
  }
  return fs.map(function (f) { return f(); }).join("|") + ":" + i;
}
function capturedAfter(p, out) {
  var i;
  for (i = 0; i < 64; ++i) out[i] = p[i] & 3;
  var f = function () { return i + 1; };
  return f(); // 65
}
function sloppyWrite(i, p, out) {
  for (i = 0; i < 64; ++i) {
    out[i] = p[i] & 255;
    if (i === 10) arguments[0] = 60;
  }
  return i + ":" + arguments[0];
}
function sloppyRead(i, p, out) {
  for (i = 0; i < 64; ++i) out[i] = p[i] & 31;
  return arguments[0] + ":" + i;
}
function strictParam(i, p, out) {
  "use strict";
  for (i = 0; i < 64; ++i) out[i] = p[i] & 255;
  return i + ":" + arguments[0];
}
function withEval(p, out) {
  var i;
  for (i = 0; i < 64; ++i) out[i] = p[i] & 7;
  return eval("i * 3") + ":" + i;
}
function evalInLoop(p, out) {
  var i, n = 0;
  for (i = 0; i < 64; ++i) {
    out[i] = p[i] & 15;
    n++;
    if (i === 5) eval("i = 62");
  }
  return i + ":" + n;
}
function fromVar(p, out, s) {
  var i = "str";
  for (i = s; i < 64; ++i) out[i] = p[i] & 255;
  return typeof i + i;
}
function fromConst(p, out) {
  var i = "str";
  for (i = 8; i < 64; ++i) out[i] = (p[i] >> 1) & 255;
  return typeof i + i;
}
var g = "g";
function moduleCounter(p, out) {
  for (g = 0; g < 64; ++g) out[g] = (p[g] >> 3) & 255;
  return g;
}
function nested(p, out) {
  var i, j, t = 0;
  for (j = 0; j < 4; j++) {
    for (i = 0; i < 64; ++i) out[i] = (p[i] + j) & 255;
    t += i + out[j];
  }
  return t + ":" + i + ":" + j;
}
function mix(o, h) {
  for (let q = 0; q < 64; q++) h = (h * 31 + o[q]) % 1000003;
  return h;
}
function main() {
  const p = new Int32Array(64), o = new Uint8Array(64);
  for (let q = 0; q < 64; q++) p[q] = ((q * 37) % 91 - 45) * 17;
  // eval, sloppy-arguments and module-counter functions get their own arrays: they leave the owners of p and o proven
  const p2 = new Int32Array(64), o2 = new Uint8Array(64);
  p2.set(p);
  const r = [];
  let h = 0;
  r.push(after(p, o)); h = mix(o, h);
  r.push(startsAtEnd(p, o)); h = mix(o, h);
  r.push(brk(p, o)); h = mix(o, h);
  r.push(cont(p, o)); h = mix(o, h);
  r.push(ret(p, o)); h = mix(o, h);
  r.push(closures(p, o)); h = mix(o, h);
  r.push(capturedAfter(p, o)); h = mix(o, h);
  r.push(sloppyWrite(5, p2, o2)); h = mix(o2, h);
  r.push(sloppyRead(7, p2, o2)); h = mix(o2, h);
  r.push(strictParam(9, p, o)); h = mix(o, h);
  r.push(withEval(p2, o2)); h = mix(o2, h);
  r.push(evalInLoop(p2, o2)); h = mix(o2, h);
  r.push(fromVar(p, o, 60)); h = mix(o, h);
  r.push(fromVar(p, o, 70)); h = mix(o, h);
  r.push(fromConst(p, o)); h = mix(o, h);
  r.push(moduleCounter(p2, o2) + ":" + g); h = mix(o2, h);
  r.push(nested(p, o)); h = mix(o, h);
  console.log(r.join(","), h);
}
main();
