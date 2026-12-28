export class Scanner {
  static Scanner = class Scanner {
    readonly string: string;
    pos = 0;
    constructor(string: string) { this.string = string; }
    isEos(): boolean { return this.pos >= this.string.length; }
  };
  private _scanner: InstanceType<typeof Scanner.Scanner> | null = null;
  scanSetup(s: string): void { this._scanner = new Scanner.Scanner(s); }
  done(): boolean { return this._scanner!.isEos(); }
}
const s = new Scanner();
s.scanSetup("ab");
console.log("eos", s.done());
const inner: any = new Scanner.Scanner("");
console.log("typeof", typeof inner.isEos, inner.isEos());
console.log("outer", s instanceof Scanner, s instanceof Scanner.Scanner, s instanceof (inner.constructor as any));
console.log("inner", inner instanceof Scanner, inner instanceof Scanner.Scanner);
console.log("names", Scanner.name, Scanner.Scanner.name, inner.constructor.name);

// Inside the inner class its own name is the inner class; everywhere else it is the outer one.
class Box {
  static value = 1;
  static make() { return new Box(); }
  static who() { return "outer"; }
  static Box = class Box {
    static value = 2;
    static copy = Box.value + 10;
    static log: string[] = [];
    static { Box.log.push("block " + Box.value); Box.value++; }
    own = Box.value;
    ctor: number;
    constructor() { this.ctor = Box.value; }
    static make() { return new Box(); }
    static who() { return "inner"; }
    static read() { return Box.value; }
    static call() { return Box.who(); }
    static self() { return Box; }
    method() { return Box.value; }
    is(x: unknown) { return x instanceof Box; }
    closure() { return [1].map(() => (() => Box.value + ":" + Box.who())())[0]; }
    shadow(Box: { value: string }) { return Box.value; }
  };
  static after = Box.value;
  read() { return Box.value + ":" + Box.who(); }
}
const b = new Box();
const i = new Box.Box();
console.log("static", Box.Box.value, Box.Box.copy, Box.Box.log.join(), Box.Box.read(), Box.Box.call());
console.log("instance", i.own, i.ctor, i.method(), i.closure(), i.shadow({ value: "param" }));
console.log("self", Box.Box.self() === Box.Box, (Box.Box as any) === Box);
console.log("make", Box.Box.make() instanceof Box.Box, Box.make() instanceof Box, Box.make() instanceof Box.Box);
console.log("is", i.is(i), i.is(b));
console.log("outside", Box.value, Box.after, Box.who(), b.read(), Box.name, Box.Box.name);

// A colliding expression that is not nested in the class of that name.
const other = { Box: class Box { static value = 3; static read() { return Box.value; } } };
console.log("object", other.Box.read(), Box.value, new other.Box() instanceof Box);
console.log("in place", new (class Box { static who() { return "in place"; } call() { return Box.who(); } })().call());

function local(n: number) {
  class Item {
    static value = n;
    static who() { return "outer"; }
    static Item = class Item {
      static value = n + 1;
      own = Item.value;
      static who() { return "inner"; }
      static read() { return Item.value + ":" + Item.who(); }
      static make() { return new Item(); }
      closure() { return (() => Item.value)(); }
      hasInner() { return "own" in this; }
    };
    read() { return Item.value + ":" + Item.who(); }
  }
  const o = new Item();
  const j = new Item.Item();
  console.log("local", Item.Item.read(), j.own, j.closure(), j.hasInner(), o.read());
  console.log("local names", Item.name, Item.Item.name, (Item.Item as any) === Item);
  console.log("local instanceof", j instanceof Item.Item, j instanceof Item, o instanceof Item, o instanceof Item.Item);
  console.log("local make", Item.Item.make() instanceof Item.Item, Item.Item.make() instanceof Item);
}
local(1);
local(5);
{
  class Item {
    static value = "block outer";
    static Item = class Item {
      static value = "block inner";
      static read() { return Item.value; }
      method() { return Item.value; }
    };
    method() { return Item.value; }
  }
  console.log(Item.Item.read(), new Item.Item().method(), new Item().method(), Item.name, Item.Item.name);
}
