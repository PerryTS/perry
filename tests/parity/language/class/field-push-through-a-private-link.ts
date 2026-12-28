// `this.#a.#items.push(x)` where the class is evaluated more than once: every
// evaluation has private names of its own, and the array grows many times
// while other objects are allocated.
function make(tag: string) {
  return class Node {
    #items: unknown[] = [];
    #a: Node | null = null;
    link(a: Node | null) {
      this.#a = a;
      return tag;
    }
    get items() {
      return this.#items;
    }
    push(x: unknown) {
      return this.#a!.#items.push(x);
    }
    far(x: unknown) {
      return this.#a!.#a!.#items.push(x);
    }
    linked(a: Node) {
      return this.#a!.#items.push(this.link(a));
    }
  };
}

let wrong = 0;
for (let round = 0; round < 60; round++) {
  const Node = make("tag" + round);
  const first = new Node();
  const second = new Node();
  const third = new Node();
  first.link(second);
  second.link(third);
  const near = second.items;
  const far = third.items;
  for (let i = 0; i < 70; i++) {
    if (first.push({ i, text: "near" + i }) !== i + 1) wrong++;
    if (first.far({ i, text: "far" + i, list: [i, round] }) !== i + 1) wrong++;
  }
  if (second.items !== near || third.items !== far || near.length !== 70 || far.length !== 70) wrong++;
  for (let i = 0; i < 70; i++) {
    const a = near[i] as { i: number; text: string };
    const b = far[i] as { i: number; text: string; list: number[] };
    if (a.i !== i || a.text !== "near" + i || b.text !== "far" + i || b.list[1] !== round) wrong++;
  }
  const other = new Node();
  if (first.linked(other) !== 71 || near[70] !== "tag" + round || other.items.length !== 0) wrong++;
  if (first.push("last") !== 1 || other.items[0] !== "last") wrong++;
}
console.log("wrong", wrong);
