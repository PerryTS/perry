// R-CONST-CELL: a captured `let`, `const` or class still throws a
// ReferenceError when a closure reads it before its declaration runs, even
// when the binding holds one constant Number after that. Output must equal
// node's (plain and under PERRY_VERIFY_FACTS=1).
const kind = (e: unknown) => (e instanceof ReferenceError ? "ReferenceError" : String(e));

function tdzLet() {
  let early = "none";
  try { read(); } catch (e) { early = kind(e); }
  let x = 5;
  function read() { return x * 2; }
  return early + " " + read();
}
console.log("let", tdzLet());

function tdzConst() {
  let early = "none";
  try { read(); } catch (e) { early = kind(e); }
  const k = 4017;
  function read() { return k + 1; }
  return early + " " + read();
}
console.log("const", tdzConst());

function tdzArrow() {
  const read = () => n * 3;
  let early = "none";
  try { read(); } catch (e) { early = kind(e); }
  const n = 7;
  return early + " " + read();
}
console.log("arrow", tdzArrow());

function tdzClass() {
  const make = () => new C().v;
  let early = "none";
  try { make(); } catch (e) { early = kind(e); }
  class C { v = 11; }
  return early + " " + make();
}
console.log("class", tdzClass());

function tdzLoop() {
  const out: string[] = [];
  for (let i = 0; i < 3; i++) {
    let early = "none";
    try { read(); } catch (e) { early = kind(e); }
    const c = 9;
    function read() { return c + i; }
    out.push(early + " " + read());
  }
  return out.join(",");
}
console.log("loop", tdzLoop());
