// `a.splice(...)` works on the array read before its arguments. An argument,
// or the `valueOf` of one, may assign the variable `a`: the variable keeps
// what it was assigned, and the first array gets the change.
const kinds: Record<string, () => any> = {
  array: () => [9, 8, 7],
  empty: () => [],
  text: () => "a longer piece of text",
  none: () => undefined,
  object: () => ({ length: 1, 0: "zero" }),
};

let shared: number[] = [];

function assignTo(set: () => void, value: number): any {
  return {
    valueOf() {
      set();
      return value;
    },
  };
}

function byParameter(a: number[], next: any) {
  const before = a;
  const removed = a.splice((a = next, 1), 1, 6, 5, 4);
  return [removed, before, a];
}

const cases: Record<string, (next: any) => any[]> = {
  start(next) {
    let a: number[] = [3, 1, 2];
    const before = a;
    const removed = a.splice((a = next, 1), 1, 7);
    return [removed, before, a];
  },
  count(next) {
    let a: number[] = [3, 1, 2];
    const before = a;
    const removed = a.splice(0, (a = next, 2));
    return [removed, before, a];
  },
  item(next) {
    let a: number[] = [3, 1, 2];
    const before = a;
    const removed = a.splice(0, 0, 1, 2, 3, 4, 5, 6, 7, 8, (a = next, 9));
    return [removed, before, a];
  },
  statement(next) {
    let a: number[] = [3, 1, 2];
    const before = a;
    a.splice(0, 1, (a = next, 7));
    return [before, a];
  },
  startValueOf(next) {
    let a: number[] = [3, 1, 2];
    const before = a;
    const removed = a.splice(assignTo(() => (a = next), 1), 1, 7, 8);
    return [removed, before, a];
  },
  countValueOf(next) {
    let a: number[] = [3, 1, 2];
    const before = a;
    const removed = a.splice(1, assignTo(() => (a = next), 1), 7, 8);
    return [removed, before, a];
  },
  captured(next) {
    let a: number[] = [3, 1, 2];
    const before = a;
    const assign = () => {
      a = next;
      return 1;
    };
    const read = () => a;
    const removed = a.splice(0, assign(), 7, 8);
    return [removed, before, read()];
  },
  parameter: (next) => byParameter([3, 1, 2], next),
  module(next) {
    shared = [3, 1, 2];
    const before = shared;
    const removed = shared.splice((shared = next, 1), 1, 7, 8);
    return [removed, before, shared];
  },
  moduleValueOf(next) {
    shared = [3, 1, 2];
    const before = shared;
    const removed = shared.splice(assignTo(() => (shared = next), 1), 1);
    return [removed, before, shared];
  },
  // The variable still holds the array: it sees the longer one.
  unassigned() {
    let a: number[] = [3, 1, 2];
    const before = a;
    for (let i = 0; i < 40; i++) {
      a.splice(1, 0, i, i + 1);
    }
    return [a === before, a.length, before.length, a[1], before[80]];
  },
  // Assigned to itself.
  sameArray() {
    let a: number[] = [3, 1, 2];
    const before = a;
    const removed = a.splice((a = before, 0), 1, 4, 5, 6, 7, 8, 9);
    a.push(10);
    return [removed, a === before, a, before];
  },
};

for (const name of Object.keys(cases)) {
  for (const kind of Object.keys(kinds)) {
    console.log(name, kind, JSON.stringify(cases[name](kinds[kind]())));
  }
}

// A young array, and operands that allocate before the call makes it longer.
let wrong = 0;
for (let round = 0; round < 400; round++) {
  let a: any[] = ["a" + round, { round }];
  const before = a;
  const make = () => {
    const parts: any[] = [];
    for (let i = 0; i < 500; i++) parts.push({ i, text: "part" + i });
    if (round % 2) a = parts;
    return parts.length;
  };
  const removed = a.splice(1, 0, make(), "new" + round, 1, 2, 3, 4);
  if (removed.length !== 0 || before.length !== 8 || before[1] !== 500) wrong++;
  if (before[2] !== "new" + round || before[7].round !== round) wrong++;
  if (round % 2 ? a.length !== 500 || a[499].i !== 499 : a !== before) wrong++;
}
console.log("wrong", wrong);
