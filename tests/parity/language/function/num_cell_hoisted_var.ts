// A var read by a closure before its initializer ran holds undefined.
function early() {
  g();
  var x = 0;
  function g() { x++; }
  g();
  return x;
}
console.log(early());

function earlyRead() {
  const r = g();
  var y = 5;
  function g() { y++; return y; }
  return [r, g()].join(" ");
}
console.log(earlyRead());

function loopVar() {
  const fs: Array<() => number> = [];
  for (var i = 0; i < 3; i++) fs.push(() => i++);
  return fs.map(f => f()).join(",") + " " + i;
}
console.log(loopVar());
