// An argument of `unshift` assigns the variable the call was made through.
// The array was read before the argument: it gets the element, and the
// variable keeps the value it was assigned.
const text = "a text of some length";
const others: [string, () => any][] = [
  ["undefined", () => undefined],
  ["true", () => JSON.parse("true")],
  ["string", () => text + "!"],
  ["array", () => [9, 8, 7]],
  ["null", () => null],
];

function local(other: () => any): void {
  let a: number[] = [3, 1, 2];
  const alias = a;
  const n = a.unshift((a = other(), 5));
  console.log("local", n, alias, a);
}

function parameter(a: number[], other: () => any): void {
  const alias = a;
  const n = a.unshift((a = other(), 5));
  console.log("parameter", n, alias, a);
}

function captured(other: () => any): void {
  let a: number[] = [3, 1, 2];
  const alias = a;
  const set = () => {
    a = other();
    return 5;
  };
  const n = a.unshift(set());
  console.log("captured", n, alias, a);
}

let shared: number[] = [];
function setShared(value: any): number {
  shared = value;
  return 5;
}
function moduleVariable(other: () => any): void {
  shared = [3, 1, 2];
  const alias = shared;
  const n = shared.unshift(setShared(other()));
  console.log("module", n, alias, shared);
}

class Holder {
  items: number[] = [3, 1, 2];
  set(value: any): number {
    this.items = value;
    return 5;
  }
  add(other: () => any): void {
    const alias = this.items;
    const n = this.items.unshift(this.set(other()));
    console.log("field", n, alias, this.items);
  }
}

for (const [name, other] of others) {
  console.log(name);
  local(other);
  parameter([3, 1, 2], other);
  captured(other);
  moduleVariable(other);
  new Holder().add(other);
}

// The same without an assignment, through growth: the variable, the alias and
// a closure see one array.
function makeText(n: number): number {
  let parts: string[] = [];
  for (let i = 0; i < 20000; i++) parts.push("part " + (i + n));
  return parts.length + n;
}
function grows(): void {
  let a: number[] = [];
  const alias = a;
  const read = () => a.length;
  for (let i = 0; i < 40; i++) a.unshift(makeText(i));
  console.log(a === alias, a.length, alias.length, read(), a[0], alias[39]);
  a = [];
  console.log(read(), alias.length);
}
grows();

function young(): void {
  for (let round = 0; round < 40; round++) {
    let a = [round, round + 1];
    const alias = a;
    const n = a.unshift(makeText(round));
    if (n !== 3 || alias.length !== 3 || a !== alias || alias[0] !== 20000 + round || alias[1] !== round) {
      console.log("differs", round, n, alias, a);
    }
  }
  console.log("young done");
}
young();
