// CM1: declared class prototypes (many methods, accessors, statics) == node.
class Shape {
  constructor(n) { this.n = n; }
  area() { return 0; }
  perimeter() { return 1; }
  name() { return "shape" + this.n; }
  scale(k) { this.n *= k; return this; }
  toString() { return "S(" + this.n + ")"; }
  get size() { return this.n; }
  set size(v) { this.n = v; }
  get readOnly() { return "ro" + this.n; }
  set writeOnly(v) { this.w = v; }
  [Symbol.iterator]() { let i = 0; const n = this.n; return { next: () => (i < n ? { value: i++, done: false } : { value: undefined, done: true }) }; }
  static make(n) { return new this(n); }
  static get kind() { return "Shape"; }
  static tag = "t";
  m1() { return 1; } m2() { return 2; } m3() { return 3; } m4() { return 4; }
  m5() { return 5; } m6() { return 6; } m7() { return 7; } m8() { return 8; }
}
class Rect extends Shape {
  constructor(w, h) { super(w * h); this.w2 = w; this.h2 = h; }
  area() { return this.w2 * this.h2; }
  name() { return "rect/" + super.name(); }
  get size() { return super.size * 10; }
  set size(v) { super.size = v + 1; }
  static make(w, h) { return new Rect(w, h); }
  diag() { return Math.sqrt(this.w2 * this.w2 + this.h2 * this.h2); }
}
class Square extends Rect {
  constructor(s) { super(s, s); }
  name() { return "square/" + super.name(); }
  m3() { return 30 + super.m3(); }
}

function desc(o) {
  const out = [];
  for (const k of Reflect.ownKeys(o)) {
    const d = Object.getOwnPropertyDescriptor(o, k);
    const kind = "value" in d ? typeof d.value : (d.get ? "g" : "") + (d.set ? "s" : "");
    out.push(String(k) + ":" + kind + ":" + (d.writable === undefined ? "-" : d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : ""));
  }
  return out.join(" ");
}
for (const C of [Shape, Rect, Square]) {
  console.log(C.name, "proto:", desc(C.prototype));
  console.log(C.name, "names:", Object.getOwnPropertyNames(C.prototype).join(","));
  console.log(C.name, "keys:", JSON.stringify(Object.keys(C.prototype)));
  const fi = []; for (const k in C.prototype) fi.push(k); console.log(C.name, "for-in:", fi.join(","));
  console.log(C.name, "ctor:", C.prototype.constructor === C, Object.getPrototypeOf(C.prototype) === (C === Shape ? Object.prototype : Object.getPrototypeOf(C).prototype));
  console.log(C.name, "statics:", Object.getOwnPropertyNames(C).sort().join(","));
}
const a = new Square(3), b = new Square(4), r = Rect.make(2, 5), s = Shape.make(4);
console.log(a.area(), a.name(), a.m3(), a.m8(), a.diag().toFixed(3), r.name(), r.area(), s.name(), s.area());
console.log(a.area === b.area, a.name === Square.prototype.name, r.m1 === s.m1, a.m3 === s.m3);
console.log(a.size, (a.size = 5, a.n), a.readOnly, String(s), [...new Shape(3)].join(","), Shape.kind, Shape.tag);
console.log(typeof Shape.prototype.area, Shape.prototype.area.name, Shape.prototype.area.length, Shape.prototype.scale.length);
const gd = Object.getOwnPropertyDescriptor(Shape.prototype, "size");
console.log(gd.get.name, gd.set.name, gd.set.length, Object.getOwnPropertyDescriptor(Shape.prototype, "writeOnly").get);

// Later prototype edits.
Shape.prototype.extra = function () { return "x" + this.n; };
console.log(a.extra(), Object.keys(Shape.prototype).join(","));
delete Shape.prototype.m5;
console.log("m5" in a, typeof a.m5, Object.getOwnPropertyNames(Shape.prototype).length);
Rect.prototype.area = function () { return -1; };
console.log(a.area(), r.area(), Object.getOwnPropertyDescriptor(Rect.prototype, "area").enumerable);
Object.defineProperty(Square.prototype, "m3", { value: () => 99, enumerable: true });
console.log(a.m3(), Object.keys(Square.prototype).join(","));
Shape.prototype.m1 = function () { return 11; };
console.log(a.m1(), s.m1(), desc(Shape.prototype).split(" ").slice(0, 4).join(" "));
const Mix = { m2() { return "mix"; } };
Object.setPrototypeOf(Rect.prototype, Mix);
console.log(a.m2(), r.m2(), typeof a.m4, a instanceof Shape, a instanceof Rect);
Object.freeze(Square.prototype);
console.log(Object.isFrozen(Square.prototype), Object.getOwnPropertyNames(Square.prototype).join(","));
