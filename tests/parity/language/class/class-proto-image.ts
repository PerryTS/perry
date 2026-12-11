// R-CLASS-PROTO-IMAGE: a declared class's prototype is born on the image key
// list of its static content (constructor, then the members in ClassBody
// order, every key non-enumerable). Own key order, descriptors, accessors,
// a known-symbol member, statics, a subclass, a class extended later at
// runtime, a twin class with the same member names, and prototypes mutated
// after their birth.
class Shape {
  w: number;
  h: number;
  constructor(w: number, h: number) {
    this.w = w;
    this.h = h;
  }
  area() {
    return this.w * this.h;
  }
  get size() {
    return this.w + this.h;
  }
  set size(v: number) {
    this.w = v;
    this.h = v;
  }
  describe() {
    return "shape " + this.area();
  }
  get label() {
    return "L" + this.w;
  }
  *[Symbol.iterator]() {
    yield this.w;
    yield this.h;
  }
  static make(n: number) {
    return new Shape(n, n);
  }
  static kind = "shape";
}
class Twin {
  w: number;
  constructor(w: number) {
    this.w = w;
  }
  area() {
    return this.w;
  }
  describe() {
    return "twin " + this.w;
  }
}
class Same {
  w: number;
  constructor(w: number) {
    this.w = w;
  }
  area() {
    return -this.w;
  }
  describe() {
    return "same " + this.w;
  }
}
class Square extends Shape {
  constructor(n: number) {
    super(n, n);
  }
  area() {
    return super.area() + 0;
  }
  diagonal() {
    return Math.round(Math.sqrt(2) * this.w * 1000) / 1000;
  }
  set only(v: number) {
    this.w = v;
  }
}
function extendLater(Base: any) {
  return class Later extends Base {
    extra() {
      return "extra " + this.area();
    }
    area() {
      return super.area() * 10;
    }
  };
}
function show(label: string, o: any) {
  const names = Object.getOwnPropertyNames(o);
  console.log(label, JSON.stringify(names), JSON.stringify(Object.keys(o)));
  for (const n of names) {
    const d = Object.getOwnPropertyDescriptor(o, n)!;
    const flags = (d.writable ? "w" : "-") + (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-");
    console.log("  " + n, typeof d.value, typeof d.get, typeof d.set, flags);
  }
  console.log("  symbols", Object.getOwnPropertySymbols(o).map(String).join(","));
  const inh: string[] = [];
  for (const k in o) inh.push(k);
  console.log("  for-in", inh.join(","));
}
const s = new Shape(2, 3);
show("Shape.prototype", Shape.prototype);
show("Twin.prototype", Twin.prototype);
show("Same.prototype", Same.prototype);
show("Square.prototype", Square.prototype);
const statics = Object.getOwnPropertyNames(Shape).sort();
console.log("Shape statics", JSON.stringify(statics));
for (const n of ["make", "kind", "prototype"]) {
  const d = Object.getOwnPropertyDescriptor(Shape, n)!;
  console.log("  " + n, typeof d.value, d.writable, d.enumerable, d.configurable);
}
console.log("Shape.make", Shape.make(4).area(), Shape.kind, Shape.prototype.constructor === Shape);
console.log("instance", s.area(), s.size, s.describe(), s.label, [...s].join("+"));
s.size = 5;
console.log("after set", s.w, s.h, s.area(), JSON.stringify(Object.keys(s)));
const q = new Square(3);
console.log("square", q.area(), q.diagonal(), q.size, q instanceof Shape, q instanceof Square);
q.only = 7;
console.log("square only", q.w, q.describe(), Object.getPrototypeOf(Square.prototype) === Shape.prototype);
const Later = extendLater(Square);
show("Later.prototype", Later.prototype);
const l = new Later(2);
console.log("later", l.extra(), l.area(), l.diagonal(), l instanceof Square, Object.getPrototypeOf(Later.prototype) === Square.prototype);
console.log("twin vs same", new Twin(3).describe(), new Same(3).describe(), new Twin(3).area(), new Same(3).area());
(Shape.prototype as any).added = function () {
  return "added " + this.w;
};
show("Shape.prototype mutated", Shape.prototype);
console.log("added", (s as any).added(), (q as any).added());
delete (Twin.prototype as any).describe;
show("Twin.prototype deleted", Twin.prototype);
show("Same.prototype after", Same.prototype);
Object.defineProperty(Same.prototype, "area", { enumerable: true });
show("Same.prototype enumerable", Same.prototype);
console.log("twin describe", typeof (new Twin(1) as any).describe, new Same(2).area());
