// The compiler knows the string that a `const` holds and uses it without the
// variable. The read still happens: it throws until the declaration has run.
const attempt = (name: string, run: () => unknown): void => {
  try {
    console.log(name, String(run()));
  } catch (error) {
    console.log(name, (error as Error).name, (error as Error).message);
  }
};
const log: string[] = [];
const note = (name: string, value: any): any => {
  log.push(name);
  return value;
};

const stores: [string, (op: number, target: any) => void][] = [
  ["store", (op, target) => {
    switch (op) {
      case 0:
        const KEY = "name";
        target[KEY] = note("value", 1);
        break;
      default:
        target[KEY] = note("value", 2);
    }
  }],
  ["store into a call", (op, target) => {
    switch (op) {
      case 0:
        const KEY = "name";
        note("receiver", target)[KEY] = note("value", 1);
        break;
      default:
        note("receiver", target)[KEY] = note("value", 2);
    }
  }],
  ["add", (op, target) => {
    switch (op) {
      case 0:
        const KEY = "name";
        target[KEY] += note("value", 1);
        break;
      default:
        target[KEY] += note("value", 2);
    }
  }],
  ["store if nullish", (op, target) => {
    switch (op) {
      case 0:
        const KEY = "name";
        target[KEY] ??= note("value", 1);
        break;
      default:
        target[KEY] ??= note("value", 2);
    }
  }],
  ["array pattern", (op, target) => {
    switch (op) {
      case 0:
        const KEY = "name";
        [target[KEY]] = [1];
        break;
      default:
        [target[KEY]] = [2];
    }
  }],
  ["object pattern", (op, target) => {
    switch (op) {
      case 0:
        const KEY = "name";
        ({ a: target[KEY] } = { a: 1 });
        break;
      default:
        ({ a: target[KEY] } = { a: 2 });
    }
  }],
  ["loop head", (op, target) => {
    switch (op) {
      case 0:
        const KEY = "name";
        for (target[KEY] of [1, 2]);
        break;
      default:
        for (target[KEY] of [3, 4]);
    }
  }],
];
for (const [name, store] of stores) {
  for (const op of [0, 1]) {
    const target: any = {};
    attempt(`${name} ${op}`, () => store(op, target));
    console.log(JSON.stringify(target), log.splice(0).join());
  }
}
// The receiver is read before the key.
function receiverFirst(op: number): void {
  switch (op) {
    case 0:
      const target: any = {};
      const KEY = "name";
      target[KEY] = 1;
      console.log(JSON.stringify(target));
      break;
    default:
      target[KEY] = 2;
  }
}
attempt("receiver 0", () => receiverFirst(0));
attempt("receiver 1", () => receiverFirst(1));
// A loop of this form stores with a copy that knows the name of the key.
function storeLoop(op: number, items: any[]): void {
  switch (op) {
    case 0:
      const KEY = "size";
    case 1:
      for (let round = 0; round < 50; round++) {
        for (let i = 0; i < 256; i++) {
          const item = items[i];
          item[KEY] = round + i;
        }
      }
  }
}
for (const op of [0, 1]) {
  const items = Array.from({ length: 256 }, () => ({ size: -1 }));
  attempt(`loop ${op}`, () => storeLoop(op, items));
  console.log(items[0].size, items[255].size);
}
class Box {
  size = 1;
  set(op: number): number {
    switch (op) {
      case 0:
        const SIZE = "size";
        this[SIZE] = 2;
        break;
      default:
        this[SIZE] = 3;
    }
    return this.size;
  }
}
const box = new Box();
attempt("field 0", () => box.set(0));
attempt("field 1", () => box.set(1));
console.log(box.size);
export {};
