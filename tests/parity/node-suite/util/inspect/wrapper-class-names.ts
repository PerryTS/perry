// A primitive wrapper prints its class and its `Symbol.toStringTag`.
import util from "node:util";

class Text extends String {}
class Count extends Number {}
class Flag extends Boolean {}
class Tagged extends Text {
  get [Symbol.toStringTag]() {
    return "Tag";
  }
}
class Throws extends Count {
  get [Symbol.toStringTag](): string {
    throw new Error("not shown");
  }
}
const withoutPrototype = (value: object) => Object.setPrototypeOf(value, null);
const withTag = (value: object, tag: string) => Object.defineProperty(value, Symbol.toStringTag, { value: tag });

const values: Record<string, any> = {
  text: new Text("it's"),
  count: new Count(-0),
  flag: new Flag(true),
  tagged: new Tagged("t"),
  throws: new Throws(1),
  anonymous: new (class extends String {})("x"),
  plain: [new String("s"), new Number(1), new Boolean(false), Object(1n), Object(Symbol("d")), Object(Symbol())],
  ownConstructor: Object.assign(new Number(1), { constructor: 5 }),
  otherPrototype: Object.setPrototypeOf(new Number(1), String.prototype),
  nullString: withoutPrototype(new String("ab")),
  nullBigInt: withoutPrototype(Object(1n)),
  nullSymbol: withoutPrototype(Object(Symbol("p"))),
  tag: withTag(Object(1n), "Big"),
  ownTag: withTag(new Number(1), "Number"),
  nullTag: withTag(withoutPrototype(new Number(1)), "None"),
};
for (const [name, value] of Object.entries(values)) {
  console.log(name, value);
  console.log(name, util.format("%s %O", value, value));
  console.log(name, JSON.stringify(util.inspect({ value }, { depth: 0, colors: true })));
  if (Array.isArray(value)) continue;
  value.key = 1;
  console.log(name, util.inspect(value), util.inspect({ value }, { depth: 0 }));
}

// The realm's own prototype names its class, whatever its `constructor` is.
const prototype: any = String.prototype;
Object.defineProperty(prototype, "constructor", { value: class Other extends String {}, configurable: true });
console.log("replaced", new String("a"), new Text("b"));
delete prototype.constructor;
console.log("deleted", new String("a"));
