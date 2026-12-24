import assert from "node:assert";

const { Assert } = assert as any;
class Mine extends Assert {
  tag = "mine";
  isOne(value: unknown) {
    (this as any).strictEqual(value, 1);
    return this.tag;
  }
}
const mine: any = new Mine();
console.log(mine instanceof Mine, mine instanceof Assert, mine.isOne(1));
const failure = (run: () => void) => {
  try {
    run();
    console.log("no error");
  } catch (e: any) {
    console.log(e.name, e.code, e instanceof assert.AssertionError, e.actual, e.expected);
  }
};
failure(() => mine.isOne(2));
failure(() => mine.equal(1, "1"));
class Loose extends Assert {
  constructor() {
    super({ strict: false });
  }
}
const loose: any = new Loose();
failure(() => loose.equal(1, "1"));
failure(() => loose.deepEqual([1], [2]));
class Plain extends Assert {
  constructor() {
    super({ skipPrototype: true });
  }
  deepStrictEqual() {
    return "own";
  }
}
failure(() => (new Plain() as any).strictEqual(1, 2));
console.log((new Plain() as any).deepStrictEqual(1, 2), (new Plain() as any).deepEqual(1, 2));
