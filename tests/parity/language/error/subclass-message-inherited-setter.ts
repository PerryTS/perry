// `super(message)` into an Error-family parent defines `message`
// (CreateNonEnumerableDataPropertyOrThrow): an inherited `message` setter
// never runs, and the instance owns the property (#16411).
function show(label: string, e: object) {
  const d = Object.getOwnPropertyDescriptor(e, "message");
  console.log(label, Object.hasOwn(e, "message"), (e as any).message,
    d && d.enumerable, d && d.writable, d && d.configurable);
}

class Base extends Error {}
Object.defineProperty(Base.prototype, "message", {
  set(v) { console.log("setter ran", v); },
  configurable: true,
});
class E extends Base { constructor() { super("m"); } }
show("indirect", new E());

class Direct extends Error { constructor() { super("d"); } }
Object.defineProperty(Direct.prototype, "message", {
  set(v) { console.log("setter ran", v); },
  configurable: true,
});
show("direct", new Direct());

class T extends TypeError { constructor() { super("t"); } }
Object.defineProperty(T.prototype, "message", {
  set(v) { console.log("setter ran", v); },
  get() { return "inherited"; },
  configurable: true,
});
show("native", new T());

class Implicit extends Base {}
show("implicit", new Implicit("i"));

class Plain extends Error { constructor() { super("p"); } }
show("plain", new Plain());
