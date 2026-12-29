// Sloppy code: a store into an array under a key that is a string by its
// declared type only. The key is converted, and a rejected store is silent.
class Named { name: any; text: string; constructor(v: any) { this.name = v; this.text = v; } }
const values: any[] = [undefined, null, true, "a", "1", 2, -0, { toString: () => "obj" }, [3], Symbol.iterator];
for (const v of values) {
  const list: any[] = [0], n = new Named(v), e: any = { message: v, name: v };
  list[n.name] = "x";
  list[n.text] += "y";
  const plain: any[] = [0];
  plain[n.text] = "w";
  plain[e.name] = "x";
  console.log(Reflect.ownKeys(plain).map(String).join(), plain[v as any]);
  list[e.message] += "z";
  console.log(typeof v, list.length, Reflect.ownKeys(list).map(String).join(), list[v as any], list[n.name]);
}
const frozen: any[] = Object.freeze([0]) as any;
frozen[new Named(undefined).name] = 1;
frozen[new Named("0").text] = 1;
console.log(frozen.length, Object.keys(frozen).join(), frozen[0]);
