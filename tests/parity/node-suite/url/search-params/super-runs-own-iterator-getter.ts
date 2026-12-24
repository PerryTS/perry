// The URLSearchParams constructor compares the Symbol.iterator of an object it
// is given with the one of the object it fills, so a getter that a subclass
// defines runs inside super(). What the getter stores is there afterwards.
import { URLSearchParams as Imported } from "node:url";
import * as url from "node:url";

let self: any;
class Params extends URLSearchParams {
  get [Symbol.iterator](): any {
    self = this;
    return function* () {
      yield ["never", "0"];
    };
  }
}
const source: any = new URLSearchParams("a=1");
Object.defineProperty(source, Symbol.iterator, {
  value: function* () {
    console.log(typeof self, self === undefined, self instanceof URLSearchParams);
    if (self) console.log("the iterator sees the object");
    yield ["b", "2"];
  },
});
const made = new Params(source);
console.log(self ? self === made : "never set");

let hit: any;
function show(name: string, run: () => any) {
  hit = undefined;
  const object = run();
  console.log(name, hit ? hit === object : "not read");
}
const given = () => new URLSearchParams("a=1");
class Global extends URLSearchParams {
  get [Symbol.iterator](): any {
    hit = this;
    return null;
  }
}
class Deep extends Global {}
class Spread extends URLSearchParams {
  constructor(...args: any[]) {
    super(...(args as [any]));
  }
  get [Symbol.iterator](): any {
    hit = this;
    return null;
  }
}
class FromImport extends Imported {
  get [Symbol.iterator](): any {
    hit = this;
    return null;
  }
}
class FromNamespace extends url.URLSearchParams {
  get [Symbol.iterator](): any {
    hit = this;
    return null;
  }
}
show("global", () => new Global(given()));
show("string", () => new Global("a=1"));
show("nothing", () => new Global());
show("deep", () => new Deep(given()));
show("spread", () => new Spread(given()));
show("import", () => new FromImport(given()));
show("namespace", () => new FromNamespace(given()));
show("Reflect.construct", () => Reflect.construct(URLSearchParams, [given()], Global));
