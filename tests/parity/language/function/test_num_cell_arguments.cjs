// Sloppy-mode mapped arguments alias a captured parameter.
function f(a) {
  const inc = () => a++;
  arguments[0] = "7";
  const old = inc();
  return [typeof old, old, typeof a, a].join(" ");
}
console.log(f(1));
function g(a) {
  const bump = () => { a += 1; return a; };
  bump();
  return [arguments[0], bump()].join(" ");
}
console.log(g(5));
