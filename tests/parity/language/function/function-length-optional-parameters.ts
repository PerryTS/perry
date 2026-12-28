// `x?: T` is a plain parameter once TypeScript is erased, so `length` counts it.
// Only an initializer or a rest parameter ends the count (ECMA-262
// ExpectedArgumentCount).
function keep<T>(f: T): any {
  return [f][0];
}

function decl(a: any, b?: any) { return a; }
function allOptional(a?: any, b?: any, c?: any) { return a; }
function beforeDefault(a?: any, b = 1, ...rest: any[]) { return b; }
function afterDefault(a: any, b = 1, c?: any) { return c; }
function beforeRest(a: any, b?: any, ...rest: any[]) { return rest.length; }
function undefinedDefault(a: any, b: any = undefined) { return b; }
function voidDefault(a: any, b: any = void 0, c?: any) { return b; }
function typed(a: number, b?: number, c?: { d: string }) { return a; }
function readsArguments(a: any, b?: any) { return arguments.length; }
function generic<T>(a: T, b?: T) { return b === undefined ? a : b; }
console.log("declaration", decl.length, allOptional.length, typed.length, readsArguments.length, generic.length);
console.log("mixed", beforeDefault.length, afterDefault.length, beforeRest.length);
console.log("initializer", undefinedDefault.length, voidDefault.length);
console.log("as a value", keep(decl).length, keep(beforeDefault).length, keep(undefinedDefault).length);

const expr = function (a: any, b?: any) { return b; };
const arrow = (a?: any, b?: any) => b;
const arrowMixed = (a?: any, b = 1, ...rest: any[]) => b;
const asyncArrow = async (a: any, b?: any) => b;
console.log("expression", expr.length, arrow.length, arrowMixed.length, asyncArrow.length);

async function asyncDecl(a: any, b?: any) { return b; }
function* gen(a: any, b?: any) { yield b; }
async function* asyncGen(a?: any, b?: any, c = 1) { yield c; }
console.log("async and generator", asyncDecl.length, gen.length, asyncGen.length);

const sym = Symbol("m");
const key = "computed" + String(1);
class K {
  x: any;
  constructor(a: any, b?: any) { this.x = b; }
  m(a: any, b?: any) { return b; }
  mixed(a?: any, b = 1, ...rest: any[]) { return b; }
  async am(a?: any) { return a; }
  *gm(a: any, b?: any) { yield b; }
  [sym](a: any, b?: any) { return b; }
  [key](a?: any) { return a; }
  static s(a: any, b?: any) { return b; }
  static async sa(a?: any, b = 1) { return b; }
  static *sg(a: any, b?: any) { yield b; }
  static [key](a: any, b?: any, c?: any) { return c; }
  set plain(v: any) { this.x = v; }
  static set plain(v: any) {}
}
class Sub extends K {
  constructor(a: any, b?: any, c?: any) { super(a, b); this.x = c; }
}
const k: any = new K(1);
const S: any = K;
console.log("constructor", K.length, Sub.length, keep(K).length, keep(class { constructor(a?: any) {} }).length);
console.log("method", k.m.length, k.mixed.length, k.am.length, k.gm.length, k[sym].length, k[key].length);
console.log("static", K.s.length, K.sa.length, K.sg.length, S[key].length);
const setter = (o: any, p: string) => Object.getOwnPropertyDescriptor(o, p)!.set!.length;
console.log("setter", setter(K.prototype, "plain"), setter(K, "plain"));

const literal: any = {
  m(a: any, b?: any) { return b; },
  arrow: (a?: any) => a,
  async am(a: any, b?: any) { return b; },
  *gm(a?: any, b = 1) { yield b; },
  [key](a: any, b?: any) { return b; },
  set v(x: any) {},
};
console.log("object literal", literal.m.length, literal.arrow.length, literal.am.length, literal.gm.length, literal[key].length, setter(literal, "v"));

function outer(n: any) {
  function inner(a: any, b?: any) { return [n, b]; }
  const captured = (a: any, b?: any) => [n, b];
  return [inner, captured, class { constructor(a: any, b?: any) { n; } m(a?: any) { return n; } }] as any[];
}
const [inner, captured, Local] = outer(1);
console.log("nested", inner.length, captured.length, Local.length, new Local().m.length);

console.log("bind", decl.bind(null).length, decl.bind(null, 1).length, decl.bind(null, 1, 2, 3).length,
  arrow.bind(null, 1).length, k.m.bind(k, 1).length, beforeDefault.bind(null).length);
console.log("descriptor", JSON.stringify(Object.getOwnPropertyDescriptor(decl, "length")));

// Calls that pass fewer or more arguments than `length` bind the same values.
const show = (...args: any[]) => (a: any, b?: any) => [args.length, a, b === undefined];
console.log("short calls", keep(expr)(1), keep(expr).call(null, 1), keep(expr).apply(null, [1, 2, 3]),
  Reflect.apply(keep(arrow), null, []), [5].map(keep(expr))[0], new S(1).x, new S(1, 2, 3).x, show(1)(2));
console.log("arguments", keep(readsArguments)(1), keep(readsArguments)(), keep(readsArguments)(1, 2, 3));
console.log("rest", keep(beforeRest)(1), keep(beforeRest)(1, 2, 3, 4), keep(afterDefault)(1, 2, 3));

// Code that decides how to call a function by its `length`.
const curry = (f: any, got: any[] = []): any =>
  got.length >= f.length ? f(...got) : (x: any) => curry(f, [...got, x]);
console.log("curry", curry((a: number, b?: number, c?: number) => a + b! + c!)(1)(2)(3));
const run = (h: any) => (h.length === 3 ? h("err", "req", "res") : h("req", "res"));
console.log("dispatch", run((err: any, req: any, res?: any) => [err, req, res]), run((req: any, res?: any) => [req, res]));
