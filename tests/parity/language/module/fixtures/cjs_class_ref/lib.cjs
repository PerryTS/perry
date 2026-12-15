'use strict';
class Vec {
  constructor(n) {
    this.cap = n === undefined ? 2 : n;
    this.items = [];
    this.target = new.target === Vec ? 'Vec' : typeof new.target;
  }
  push(x) { this.items.push(x); return this; }
  size() { return this.items.length; }
  describe() { return 'Vec(' + this.cap + ')'; }
  static make() { return new Vec(5); }
}
Vec.KIND = 'vec';
class Ret {
  constructor(flag) { if (flag) return { returned: flag }; this.plain = true; }
}
class Point {
  static origin = 'o';
  static { Point.blocks = (Point.blocks || 0) + 1; }
  constructor(x, y) { this.x = x; this.y = y; }
  sum() { return this.x + this.y; }
}
let made = 0;
class Cap {
  constructor() { made++; this.id = made; }
}
exports.Vec = Vec;
exports.Ret = Ret;
exports.Point = Point;
exports.Cap = Cap;
exports.loads = (exports.loads || 0) + 1;
