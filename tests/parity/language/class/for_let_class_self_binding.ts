// A class declared in a `for (let i …)` body that captures `i` refers to
// itself by name: the name is the class on every iteration, not undefined.
const seen: any[] = [];
for (let i = 0; i < 3; i++) {
  class LR {
    x = i;
    static id = i;
    static self() {
      return LR;
    }
    me() {
      return LR;
    }
  }
  seen.push(LR);
  console.log(i, typeof LR, LR.name, LR.self() === LR, new LR().me() === LR, LR.id);
}
console.log(seen.length, seen[0] !== seen[1], seen[1] !== seen[2]);
console.log(seen.map((c) => c.self() === c), seen.map((c) => new c().x));
