// `super` in the constant text of a direct `eval`, in a method of an object and of a class.
const parent = { x: 5, m() { return 6; } };
const child = {
  __proto__: parent,
  read() { return eval("super.x"); },
  call() { return eval("super.m()"); },
  key(name: string) { return eval("super[name]"); },
};
console.log(child.read(), child.call(), child.key("x"));
const plain = { read() { return eval("super.toString") === Object.prototype.toString; } };
console.log(plain.read());
class A {
  static s = 7;
  static t() { return 8; }
  get x() { return 5; }
  m() { return 6; }
}
class B extends A {
  read() { return eval("super.x"); }
  call() { return eval("super.m()"); }
  arrow() { return (() => eval("super.x"))(); }
  field = eval("super.x");
  static read() { return eval("super.s"); }
  static call() { return eval("super.t()"); }
  assign() {
    try {
      return eval("arguments = 1");
    } catch (error: any) {
      return error.name;
    }
  }
  open() {
    try {
      return eval("1 +");
    } catch (error: any) {
      return error.name;
    }
  }
}
const b = new B();
console.log(b.read(), b.call(), b.arrow(), b.field, B.read(), B.call(), b.assign(), b.open());
