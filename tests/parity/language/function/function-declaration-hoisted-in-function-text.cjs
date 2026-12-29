// A call before the declaration inside `new Function` text and inside a direct
// `eval` in a function: every form is bound at entry, with and without a `var`
// of the same name after it.
const plainFn = new Function("var early = P(); function P() { return 1; } return early;");
function plainEval() {
  return eval("var early = P(); function P() { return 1; } early;");
}
const plainVarFn = new Function("var early = P(); function P() { return 1; } var P = function () { return 2; }; return [early, P()].join();");
function plainVarEval() {
  return eval("var early = P(); function P() { return 1; } var P = function () { return 2; }; [early, P()].join();");
}
const twiceFn = new Function("var early = P(); function P() { return 1; } function P() { return 2; } return early;");
function twiceEval() {
  return eval("var early = P(); function P() { return 1; } function P() { return 2; } early;");
}
const twiceVarFn = new Function("var early = P(); function P() { return 1; } function P() { return 2; } var P = function () { return 3; }; return [early, P()].join();");
function twiceVarEval() {
  return eval("var early = P(); function P() { return 1; } function P() { return 2; } var P = function () { return 3; }; [early, P()].join();");
}
const generatorFn = new Function("var early = P(); function* P() { yield 1; } return [...early].join();");
function generatorEval() {
  return eval("var early = P(); function* P() { yield 1; } [...early].join();");
}
const generatorVarFn = new Function("var early = P(); function* P() { yield 1; } var P = function* () { yield 2; }; return [...early, ...P()].join();");
function generatorVarEval() {
  return eval("var early = P(); function* P() { yield 1; } var P = function* () { yield 2; }; [...early, ...P()].join();");
}
const asyncFnFn = new Function("var early = P(); async function P() { return 1; } return early;");
function asyncFnEval() {
  return eval("var early = P(); async function P() { return 1; } early;");
}
const asyncFnVarFn = new Function("var early = P(); async function P() { return 1; } var P = async function () { return 2; }; return Promise.all([early, P()]).then(String);");
function asyncFnVarEval() {
  return eval("var early = P(); async function P() { return 1; } var P = async function () { return 2; }; Promise.all([early, P()]).then(String);");
}
const asyncGenFn = new Function("var early = P(); async function* P() { yield 1; } return early.next().then(function (r) { return r.value; });");
function asyncGenEval() {
  return eval("var early = P(); async function* P() { yield 1; } early.next().then(function (r) { return r.value; });");
}
const asyncGenVarFn = new Function("var early = P(); async function* P() { yield 1; } var P = async function* () { yield 2; }; return Promise.all([early.next(), P().next()]).then(function (a) { return [a[0].value, a[1].value].join(); });");
function asyncGenVarEval() {
  return eval("var early = P(); async function* P() { yield 1; } var P = async function* () { yield 2; }; Promise.all([early.next(), P().next()]).then(function (a) { return [a[0].value, a[1].value].join(); });");
}
const inArrowFn = new Function("var f = () => { var early = P(); function P() { return 1; } var P = function () { return 2; }; return [early, P()].join(); }; return f();");
function inArrowEval() {
  return eval("var f = () => { var early = P(); function P() { return 1; } var P = function () { return 2; }; return [early, P()].join(); }; f();");
}
const inMethodFn = new Function("var o = { m() { var early = P(); function P() { return 1; } var P = function () { return 2; }; return [early, P()].join(); } }; return o.m();");
function inMethodEval() {
  return eval("var o = { m() { var early = P(); function P() { return 1; } var P = function () { return 2; }; return [early, P()].join(); } }; o.m();");
}
(async () => {
  console.log("plain", await plainFn(), await plainEval());
  console.log("plainVar", await plainVarFn(), await plainVarEval());
  console.log("twice", await twiceFn(), await twiceEval());
  console.log("twiceVar", await twiceVarFn(), await twiceVarEval());
  console.log("generator", await generatorFn(), await generatorEval());
  console.log("generatorVar", await generatorVarFn(), await generatorVarEval());
  console.log("asyncFn", await asyncFnFn(), await asyncFnEval());
  console.log("asyncFnVar", await asyncFnVarFn(), await asyncFnVarEval());
  console.log("asyncGen", await asyncGenFn(), await asyncGenEval());
  console.log("asyncGenVar", await asyncGenVarFn(), await asyncGenVarEval());
  console.log("inArrow", await inArrowFn(), await inArrowEval());
  console.log("inMethod", await inMethodFn(), await inMethodEval());
})();
