// Sloppy functions: a mapped `arguments` object aliases its parameters, so a
// write through it changes the parameter and a write of the parameter shows
// through it.
function viaArguments(p) {
  arguments[0] = "x";
  return typeof p + ":" + p;
}
console.log(viaArguments(1), viaArguments(2.5));

function viaArgumentsStep(p, n) {
  for (var i = 0; i < n; i++) p++;
  arguments[0] = arguments[0] + "!";
  p += 1;
  return p + "/" + arguments[0];
}
console.log(viaArgumentsStep(1, 3), viaArgumentsStep(0.5, 1));

function seenThroughArguments(p, q) {
  p = p + q;
  q++;
  return arguments[0] + "," + arguments[1] + "," + arguments.length;
}
console.log(seenThroughArguments(1, 2), seenThroughArguments(5));

function lengthOnly(p) {
  p += arguments.length;
  p++;
  return p;
}
console.log(lengthOnly(1), lengthOnly(1, 2, 3));

function strictBody(p) {
  "use strict";
  arguments[0] = "x";
  p++;
  return p + ":" + arguments[0];
}
console.log(strictBody(1), strictBody(41));

function plain(p, n) {
  while (n > 0) { p = p * 2; n--; }
  return p;
}
console.log(plain(1, 10), plain(0.5, 2));
