// IsConcatSpreadable step 2 reads @@isConcatSpreadable of each argument: the
// getter runs. Under PERRY_FACTS_SABOTAGE=noconcatget the facts hold its body
// inactive, and the entry of the body must report it.
class Box {
  v: any = 1;
}
const b = new Box();
const o: any = {
  get [Symbol.isConcatSpreadable]() {
    b.v = "text";
    return false;
  },
};
console.log(b.v + 1, ([] as any[]).concat(o).length, b.v + 1);
