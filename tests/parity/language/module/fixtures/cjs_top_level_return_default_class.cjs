class A {
  hello() { return "hi"; }
}
if (typeof A === "function") { return; }
module.exports = A;
