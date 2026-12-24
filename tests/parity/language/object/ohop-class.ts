// A class method hasOwnProperty shadows the intrinsic, also for a subclass; a plain sibling keeps it.
class A { constructor() { this.x = 1; } hasOwnProperty(k) { return "A:" + k; } }
class B extends A { constructor() { super(); this.y = 2; } }
class C { constructor() { this.x = 1; } }
const xs = [new A(), new B(), new C(), { x: 1 }];
for (const o of xs) console.log(o.hasOwnProperty("x"));
class D { constructor() { this.z = 1; } }
D.prototype.hasOwnProperty = function (k) { return "D:" + k; };
const ys = [new D(), new D()];
for (const o of ys) console.log(o.hasOwnProperty("z"));
