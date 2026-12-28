// The key or the value of a Map and a Set is an element of a `string[]` that
// another function has stored an object into.
const item: object = { toString: () => "text" };
function store(list: (string | object)[]): void { list[1] = item; }
function names(): string[] {
  const list: string[] = ["a", "b"];
  store(list);
  return list;
}
function run(rounds: number): void {
  const list: string[] = ["a", "b"];
  store(list);
  const count = new Map<string, number>();
  const text = new Map<string, string>();
  const flag = new Map<string, boolean>();
  const byNumber = new Map<number, string>();
  const seen = new Set<string>();
  for (let i = 0; i < rounds; i++) {
    count.set(list[i % 2], i);
    text.set(list[i % 2], list[(i + 1) % 2]);
    flag.set(list[i % 2], i > 2);
    byNumber.set(i, list[i % 2]);
    seen.add(list[i % 2]);
  }
  console.log(count.size, text.size, flag.size, byNumber.size, seen.size);
  console.log(count.get(list[1]), text.get(list[1]), flag.get(list[1]), typeof byNumber.get(1), seen.has(list[1]));
  console.log(count.has("text"), count.get(names()[1]), [...count.keys()].map((k) => typeof k).join());
  console.log(count.delete(list[1]), seen.delete(list[1]), count.size, seen.size);
}
run(4);
