// R-INLINE-FRAMES: a receiver-specialized accessor body ($receiverN$pshape)
// whose every call is inlined is deleted; the frame its calls record is the
// accessor's.
function names(e: any, n: number): string {
  return String(e.stack)
    .split("\n")
    .slice(1, 1 + n)
    .map((l) => l.trim().split(" ")[1])
    .join(",");
}
function outcome(run: () => unknown): string {
  try {
    return String(run());
  } catch (e: any) {
    return e.constructor.name + ":" + e.message;
  }
}
class Base {
  _b = "";
  get tag() {
    return this._b;
  }
  set tag(value: string) {
    this._b = "base:" + value;
  }
  get strict(): string {
    if (this._b === "") throw new Error("unset");
    return this._b;
  }
}
class Derived extends Base {}
const derived = new Derived();
Object.defineProperty(Base.prototype, "tag", { enumerable: true });
console.log(
  "assign",
  outcome(() => {
    derived.tag = "v";
    return derived.tag;
  }),
);
const fresh = new Derived();
console.log(
  "throwing",
  outcome(() => fresh.strict),
  (() => {
    try {
      return fresh.strict;
    } catch (e: any) {
      return names(e, 1);
    }
  })(),
);
fresh.tag = "w";
console.log("after", fresh.strict, fresh.tag);
