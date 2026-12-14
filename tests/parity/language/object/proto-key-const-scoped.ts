// DECISIONS 217: a `const` bound to the constant "__proto__" is the literal
// key wherever its declaration has run, not only at module or function top
// level: a block at module level, a block or loop in a function, a class
// method, a closure capturing a block const. Each write runs the __proto__
// setter as in Node, in the default mode too.
const P = { tag: "P" };

{
  const k = "__proto__";
  const o: any = {};
  o[k] = P;
  console.log("module block const", o.tag, Object.getPrototypeOf(o) === P);
}

for (let i = 0; i < 2; i++) {
  const k = "__proto__";
  const o: any = {};
  o[k] = P;
  console.log("module loop const", i, o.tag);
}

let setLater: (o: any) => void = () => {};
{
  const k = "__proto__";
  setLater = (o: any) => { o[k] = P; };
}
const late: any = {};
setLater(late);
console.log("arrow capturing a module block const", late.tag);

class C {
  static s(o: any) { const k = "__proto__"; o[k] = P; return o.tag; }
  m(o: any) { const k = "__proto__"; o[k] = P; return o.tag; }
  get g() { const k = "__proto__"; const o: any = {}; o[k] = P; return o.tag; }
}
console.log("class static method", C.s({}));
console.log("class method", new C().m({}));
console.log("class getter", new C().g);

function inBlock(o: any, on: boolean) {
  if (on) { const k = "__proto__"; o[k] = P; }
  return o.tag;
}
console.log("function block const", inBlock({}, true));

function outer() {
  const k = "__proto__";
  const fnExpr = function (o: any) { o[k] = P; return o.tag; };
  const arrow = (o: any) => { o[k] = P; return o.tag; };
  return [fnExpr({}), arrow({})].join(" ");
}
console.log("function expression and arrow over a const", outer());

function nestedConst() {
  function inner() { const k = "__proto__"; const o: any = {}; o[k] = P; return o.tag; }
  return inner();
}
console.log("nested function const", nestedConst());
