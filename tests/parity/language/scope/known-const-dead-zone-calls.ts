// The compiler knows the function that a `const` holds and uses it without the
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

function add(a: number, b: number): number {
  return a + b;
}
function tag(parts: any, value: any): string {
  return `${parts.join("_")}${value}`;
}
function callInSwitch(op: number): number {
  switch (op) {
    case 0:
      const sum = add;
      return sum(1, 2);
    default:
      return sum(note("argument", 3), 4);
  }
}
function tagInSwitch(op: number): string {
  switch (op) {
    case 0:
      const mark = tag;
      return mark`a${1}b`;
    default:
      return mark`c${note("tag argument", 2)}d`;
  }
}
function spreadInSwitch(op: number, list: any): number {
  switch (op) {
    case 0:
      const sum: any = add;
      return sum(...list);
    default:
      return sum(...list);
  }
}
function callFromClosure(): string {
  const early = () => sum(5, 6);
  attempt("call from a closure", early);
  const sum = add;
  return `${early()} ${sum(7, 8)}`;
}
for (const op of [0, 1]) {
  attempt(`call ${op}`, () => callInSwitch(op));
  attempt(`tag ${op}`, () => tagInSwitch(op));
  attempt(`spread ${op}`, () => spreadInSwitch(op, [1, 2]));
}
attempt("call after the declaration", callFromClosure);
console.log("evaluated", log.splice(0).join());
export {};
