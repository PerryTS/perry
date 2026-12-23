// The constructor copies the list of another URLSearchParams when both have the
// same [Symbol.iterator], the method of `this` included; otherwise it iterates.
class Own extends URLSearchParams {
  *[Symbol.iterator](): any {
    console.log("own iterator");
    yield ["z", "9"];
  }
}
class Plain extends URLSearchParams {}
const own = new Own("a=1&b=2");
const plain = new Plain("a=1&b=2");
console.log("own of own:", new Own(own).toString());
console.log("base of own:", new URLSearchParams(own).toString());
console.log("plain of own:", new Plain(own).toString());
console.log("own of base:", new Own(new URLSearchParams("a=1&b=2")).toString());
console.log("own of plain:", new Own(plain).toString());
console.log("plain of plain:", new Plain(plain).toString());
console.log("base of plain:", new URLSearchParams(plain).toString());
const reflected: any = Reflect.construct(URLSearchParams, [own], Own);
console.log("reflected:", reflected instanceof Own, reflected.toString());
class Explicit extends URLSearchParams {
  constructor(init: any) {
    super(init);
  }
  [Symbol.iterator](): any {
    throw new Error("called");
  }
}
console.log("explicit:", new Explicit(new Explicit("x=1")).toString());

// A constructor sees its own instance, empty, while it reads the iterator.
class Getter extends URLSearchParams {
  get [Symbol.iterator](): any {
    console.log("getter", this instanceof Getter, JSON.stringify(URLSearchParams.prototype.toString.call(this)));
    return URLSearchParams.prototype[Symbol.iterator];
  }
}
console.log("new:", new Getter(new URLSearchParams("a=1")).toString());
const made: any = Reflect.construct(URLSearchParams, [new URLSearchParams("a=1")], Getter);
console.log("reflected:", made instanceof Getter, URLSearchParams.prototype.toString.call(made));

// A conversion that throws leaves the list alone, and the name is converted
// before the value.
const order: string[] = [];
const text = (name: string, fail = false): any => ({
  toString() {
    order.push(name);
    if (fail) throw new Error("fail " + name);
    const junk: any[] = [];
    for (let i = 0; i < 50000; i++) junk.push({ i });
    return name + junk.length;
  },
});
const params = new URLSearchParams("k=v");
for (const method of ["set", "append", "has", "delete"] as const) {
  try {
    (params as any)[method](text(method), text("value", true));
  } catch (error: any) {
    console.log(method, error.message, params.toString());
  }
}
params.append(text("name"), text("value"));
params.set(text("name"), text("again"));
console.log(params.toString(), params.has(text("name"), text("again")), params.getAll(text("name")).length);
params.delete(text("name"), text("again"));
console.log(params.toString(), order.join(","));
