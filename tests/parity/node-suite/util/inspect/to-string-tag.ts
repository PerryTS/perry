// `Symbol.toStringTag` prints beside the class name, unless it is that name or
// already listed as a property.
import { inspect } from "node:util";

class Tagged {
  get [Symbol.toStringTag]() {
    return "tag";
  }
}
class Child extends Tagged {
  field = 1;
}
class Same {
  get [Symbol.toStringTag]() {
    return "Same";
  }
}
class Dotted {
  get [Symbol.toStringTag]() {
    return "library.Dotted";
  }
}
class FromThis {
  name = "mine";
  get [Symbol.toStringTag]() {
    return this.name;
  }
}
class OnPrototype {}
Object.defineProperty(OnPrototype.prototype, Symbol.toStringTag, { value: "defined" });
class Throws {
  get [Symbol.toStringTag](): string {
    throw new Error("tag");
  }
}
class NotText {
  get [Symbol.toStringTag]() {
    return 5 as any;
  }
}
class Empty {
  get [Symbol.toStringTag]() {
    return "";
  }
}

console.log(new Tagged(), new Child(), [new Tagged()], { nested: new Tagged() });
console.log(new Same(), new Dotted(), new FromThis(), new OnPrototype());
console.log(new Throws(), new NotText(), new Empty());

console.log({ [Symbol.toStringTag]: "listed" });
const hidden = (target: object) => Object.defineProperty(target, Symbol.toStringTag, { value: "hidden" });
console.log(hidden({ a: 1 }), hidden(Object.create(null)), hidden({}));
console.log(Object.create({ get [Symbol.toStringTag]() { return "inherited"; } }));

console.log({ a: { b: { c: new Child() } } }, inspect({ a: new Child(), b: hidden({ a: 1 }) }, { depth: 0 }));
console.log(inspect({ child: new Child() }, { compact: false }));
console.log({ a: 1 }, new (class Untagged { a = 1; })(), Object.create(null));

// Objects of the language and of the platform.
function* numbers() {
  yield 1;
}
console.log(Math, JSON, Reflect, numbers(), [1].values(), "a"[Symbol.iterator](), Map.prototype);
console.log(new Intl.NumberFormat("en"), inspect(new Event("name")).split("\n")[0], new DisposableStack());
console.log(hidden(Object.create({ a: 1 })), Object.defineProperty({}, Symbol.toStringTag, { value: "Event" }));

// An instance whose class got its tag after the first print.
class Later {
  a = 1;
}
class LaterChild extends Later {}
const later = [new Later(), new LaterChild(), { plain: 1 }];
console.log(later);
Object.defineProperty(Later.prototype, Symbol.toStringTag, { value: "later", configurable: true });
console.log(later);
delete (Later.prototype as any)[Symbol.toStringTag];
console.log(later);

console.log(new TextEncoder(), [new TextEncoder()]);
console.log(inspect(new TextEncoder(), { compact: false }), inspect({ a: new TextEncoder() }, { depth: 0 }));

// A tag that names a class of `Intl` makes no instance of it.
const withTag = (tag: string) => Object.defineProperty({ a: 1 }, Symbol.toStringTag, { value: tag });
console.log(withTag("Intl.Fake"), withTag("Intl.NumberFormat"), withTag("Intl."));
console.log(new Intl.Collator("en"), new Intl.ListFormat("en"), new Intl.PluralRules("en"));
const branded = withTag("Intl.NumberFormat");
Object.defineProperty(branded, "__intlKind", {
  get() {
    throw new Error("read");
  },
});
console.log(branded, Object.assign(withTag("Intl.NumberFormat"), { __intlKind: "NumberFormat" }));
