// OrdinaryHasInstance step 4 reads `prototype` of the right side: the getter
// runs. Under PERRY_FACTS_SABOTAGE=noinstproto the facts hold its body
// inactive, and the entry of the body must report it.
class Box {
  v: any = 1;
}
const b = new Box();
const f: any = () => 0;
Object.defineProperty(f, "prototype", {
  get() {
    b.v = "text";
    return Object.prototype;
  },
});
console.log(b.v + 1, ({} as any) instanceof f, b.v + 1);
