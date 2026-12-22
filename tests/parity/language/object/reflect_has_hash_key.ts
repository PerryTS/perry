// A string key spelled `#x` is an ordinary property key: present when own or
// inherited, absent otherwise, and a class's private names are never visible.
class C {
  #m() {}
  #f = 1;
}
const own = { "#x": 1 };
const inherited = Object.create({ "#y": undefined });
console.log(Reflect.has(own, "#x"), "#x" in own);
console.log(Reflect.has(inherited, "#y"), "#y" in inherited);
console.log(Reflect.has(new C(), "#m"), Reflect.has(new C(), "#f"), Reflect.has({}, "#x"));
