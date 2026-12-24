// A class of a function, a block or a switch is not visible outside of it, and it keeps the name it was written with.
import { inspect } from "node:util";
const show = (label: string, f: () => any) => { let r; try { r = String(f()); } catch (e: any) { r = e.name + ": " + e.message; } console.log(label, r); };
declare const Fn: any, Block: any, Case: any, Arrow: any, Method: any, Twice: any, Shared: any, Later: any;
const names = (label: string, C: any) => { const x = new C(); console.log(label, C.name, x.constructor.name, inspect(x), Object.getPrototypeOf(x) === C.prototype); };

function run() { class Fn { a = 1; } names("function", Fn); class Child extends Fn { b = 2; } names("child", Child); return typeof Fn; }
show("in the function", run); show("typeof outside", () => typeof Fn); show("new outside", () => new Fn()); show("extends outside", () => class extends Fn {}); show("instanceof outside", () => ({}) instanceof Fn);
{ class Block { a = 1; } names("block", Block); }
show("typeof outside a block", () => typeof Block); show("new outside a block", () => new Block());
switch (1 as number) { case 1: class Case { a = 1; } names("switch", Case); }
show("outside a switch", () => typeof Case);
const arrow = () => { class Arrow { other() { return new Arrow().constructor.name; } } return new Arrow().other(); };
show("arrow", arrow); show("outside an arrow", () => typeof Arrow);
class Top { method() { class Method { a = 1; } return new Method().constructor.name; } other() { return typeof Method; } }
show("method", () => new Top().method()); show("another method", () => new Top().other());
function twice() { const r: any[] = []; { class Twice { v = 1; } r.push(new Twice()); } { class Twice { v = 2; } r.push(new Twice()); } return r.map((x) => x.constructor.name + x.v).join() + typeof Twice; }
show("two blocks", twice);
function parameter(x = () => typeof Later) { class Later {} return x() + " " + typeof Later; }
show("a default value", parameter);

// A global of the same name.
(globalThis as any).Shared = class Other { v = "global"; };
{ class Shared { v = "local"; } show("inner", () => new Shared().v + " " + Shared.name); }
show("outer", () => new Shared().v + " " + Shared.name);

// The same name as a class of the module and of an expression.
class Module { v = "module"; }
const inner = () => { class Module { v = "inner"; } return new Module().v; };
show("module class", () => new Module().v + " " + inner() + " " + new Module().v);
const Expression = class Expression { v = "expression"; };
const declared = () => { class Expression { v = "declared"; } return new Expression().v; };
show("class expression", () => new Expression().v + " " + declared() + " " + Expression.name);
const inExpression = () => { const Held = class Held { v = "held"; }; return new Held().v + Held.name; };
const inDeclaration = () => { class Held { v = "declared"; } return new Held().v + Held.name; };
show("expression in a function", () => inExpression() + " " + inDeclaration());
const usesDefault = () => new Main().v;
const localMain = () => { class Main { v = "local"; } return new Main().v; };
export default class Main { v = "default"; }
show("default export", () => usesDefault() + " " + localMain() + " " + new Main().v);
