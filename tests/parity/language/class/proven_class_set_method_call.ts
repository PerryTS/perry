// POLYCALL2: a method call over a few proven classes is a switch on the
// receiver class id with direct calls: classes inside a bundler-style module
// wrapper and at module top level, a side-effecting receiver and arguments
// (each evaluated once, receiver first), a null/undefined receiver (TypeError
// before any argument), an overridden method beside an inherited one.
var __commonJS = (cb: any, mod?: any) => function __require() {
  return mod || (0, cb[Object.keys(cb)[0]])((mod = { exports: {} }).exports, mod), mod.exports;
};
var require_shapes = __commonJS({
  "shapes.js"(exports: any) {
    class Shape { area(k: number, j: number) { return 0 * k + j; } name() { return "shape"; } }
    class Square extends Shape { s: number; constructor(s: number) { super(); this.s = s; } area(k: number, j: number) { return this.s * this.s * k + j; } }
    class Circle extends Shape { r: number; constructor(r: number) { super(); this.r = r; } area(k: number, j: number) { return 3 * this.r * this.r * k + j; } }
    class Dot extends Shape {}
    exports.Square = Square; exports.Circle = Circle; exports.Dot = Dot;
  },
});
const { Square, Circle, Dot } = require_shapes();
class Vec { x: number; constructor(x: number) { this.x = x; } cmp(o: any, t: string) { return t + "V" + (this.x - o.x); } }
class Sign { x: number; constructor(x: number) { this.x = x; } cmp(o: any, t: string) { return t + "S" + (this.x > o.x ? 1 : 0); } }

const trace: string[] = [];
function k(v: number) { trace.push("k" + v); return v; }
function j(v: number) { trace.push("j" + v); return v; }
function areaOf(x: any, i: number) { return x.area(k(i), j(i + 1)); }
function cmpOf(x: any, o: any, t: string) { return x.cmp(o, t); }

const shapes = [new Square(2), new Circle(1), new Dot(), new Square(3)];
let total = 0;
for (let i = 0; i < 8; i++) total += areaOf(shapes[i & 3], i);
console.log("total", total, trace.join(","));

const pts = [new Vec(5), new Sign(2), new Vec(1)];
const out: string[] = [];
for (let i = 0; i < 6; i++) out.push(cmpOf(pts[i % 3], pts[(i + 1) % 3], "t" + i));
console.log(out.join(" "));

let picks = 0;
function pick(i: number): any { picks++; trace.push("r" + i); return i === 1 ? null : i === 2 ? undefined : shapes[i & 3]; }
for (let i = 0; i < 4; i++) {
  trace.length = 0;
  try {
    console.log("pick", i, pick(i).area(k(i), j(i)), trace.join(","));
  } catch (e: any) {
    console.log("pick", i, e instanceof TypeError, e.message, trace.join(","));
  }
}
console.log("picks", picks, shapes.map((s: any) => s.name()).join(","));
