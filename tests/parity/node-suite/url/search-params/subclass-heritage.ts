// `class X extends URLSearchParams` defined at top level before the program
// reads any global: the implicit and the explicit constructor both construct
// through %URLSearchParams%, and the instance keeps the subclass's surface.
class Implicit extends URLSearchParams {}
class Explicit extends URLSearchParams {
  constructor(...a: any[]) {
    super(...a);
  }
}
class Query extends URLSearchParams {
  tag = "q";
  keysJoined() {
    return [...this.keys()].join("|");
  }
}

const i = new Implicit("a=1&b=2&c=3");
console.log("implicit", i.size, i.get("b"), i.toString());
const e = new Explicit("x=1&y=2");
console.log("explicit", e.size, e.get("y"), e.toString());
const empty = new Implicit();
console.log("empty", empty.size, empty.toString() === "");

console.log(
  "instanceof",
  i instanceof Implicit,
  i instanceof URLSearchParams,
  e instanceof Explicit,
  e instanceof URLSearchParams,
);
console.log(
  "prototypes",
  Object.getPrototypeOf(Implicit) === URLSearchParams,
  Object.getPrototypeOf(Implicit.prototype) === URLSearchParams.prototype,
  Object.getPrototypeOf(i) === Implicit.prototype,
);

const q = new Query("k=v&k=w&z=1");
q.append("n", "2");
q.set("z", "9");
q.delete("k", "w");
q.sort();
console.log("methods", q.tag, q.keysJoined(), q.has("n"), q.getAll("k").join(","), q.toString());
const seen: string[] = [];
q.forEach((v, k) => seen.push(k + "=" + v));
console.log("forEach", seen.join("&"));
console.log("entries", JSON.stringify([...q.entries()]));
