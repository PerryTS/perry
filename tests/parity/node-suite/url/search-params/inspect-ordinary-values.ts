// The runtime puts `[util.inspect.custom]` on URLSearchParams.prototype, and an
// instance of a subclass holds its list, or its native state, in a private key.
// Neither changes how any other value prints, dispatches a method or iterates,
// before and after the first such instance exists (#18821).
import util from "node:util";

const custom = util.inspect.custom;
const bare = Object.assign(Object.create(null), { a: 1 });
class Point {
  x = 1;
  get(name: string) {
    return `point ${name}`;
  }
}
const holder: any = {
  size: 3,
  get: (name: string) => `holder ${name}`,
  has: () => "has",
  *[Symbol.iterator]() {
    yield 1;
    yield 2;
  },
};

function ordinary(label: string) {
  console.log(label, { a: 1, b: "two" }, [{ a: 1 }], { deep: { deep: { deep: { deep: 1 } } } }, {});
  console.log(bare, { bare }, new Point(), [new Point()], Object.create({ inherited: 1 }));
  console.log(new Proxy({ a: 1 }, {}), [new Proxy({ a: [1] }, { get: () => 5 })]);
  console.log({ [Symbol("s")]: 1, z: 2 }, new Map([[{ k: 1 }, bare]]), new Set([{ v: 1 }]));
  for (const receiver of [holder, new Point()] as any[]) console.log(receiver.get("n"));
  console.log(holder.has("n"), holder.size, [...holder]);
}

function hooks(label: string) {
  const own: any = { a: 1, [custom]: () => "OWN" };
  const hookedBare = Object.create(null);
  hookedBare[custom] = () => "BARE";
  const accessor = Object.defineProperty({ a: 1 }, custom, { get: () => () => "ACCESSOR" });
  console.log(label, own, { own }, [own], hookedBare, accessor);
  console.log(Object.create({ [custom]: () => "CREATED" }));
  console.log(Object.setPrototypeOf({ b: 2 }, { [custom]: () => "LINKED" }));
  console.log(new Proxy(own, {}));
  const late: any = { a: 1 };
  console.log(late);
  late[custom] = () => "LATE";
  console.log(late);
  delete late[custom];
  console.log(late);
  class Hooked {
    v = 1;
    [custom]() {
      return `Hooked ${this.v}`;
    }
  }
  class Derived extends Hooked {}
  console.log(new Hooked(), new Derived(), { d: new Derived() });
}

ordinary("before");
console.log(new URL("http://a.b/c?d=1").searchParams.get("d"));
ordinary("after searchParams");
hooks("after searchParams");
console.log(new URLSearchParams("a=1"), [new URLSearchParams()]);

console.log(new Headers({ a: "1" }), [new Headers()]);
const form = new FormData();
form.append("k", "v");
console.log(form, { form });
ordinary("after Headers");

class Params extends URLSearchParams {
  extra = 1;
}
class MoreParams extends Params {}
console.log(new Params("a=1&b=2"), [new MoreParams("z=9")], { p: new Params() });
class MyHeaders extends Headers {
  extra = 2;
}
class MyForm extends FormData {
  extra = 3;
}
const myForm = new MyForm();
myForm.append("k", "v");
console.log(new MyHeaders({ b: "2" }), myForm, { h: new MyHeaders() });

const erased: any[] = [new Params("a=1"), new URLSearchParams("a=2"), holder];
for (const value of erased) console.log(value.get("a"), value.has("a"), [...value]);
console.log(new URLSearchParams(new Params("a=1&a=2") as any).toString());
console.log(await new Response(new Params("q=1 2")).text());
ordinary("after subclasses");
hooks("after subclasses");
