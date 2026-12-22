// Operands to the left of an `await` or `yield` are evaluated before it, and
// keep the value they had then.

const log: string[] = [];
function step(name: string, value: any = name): any {
  log.push(name);
  return value;
}
function show(name: string, value?: any): void {
  console.log(name, JSON.stringify(value), log.join(","));
  log.length = 0;
}
const list = (...items: any[]): any[] => items;
class Pair {
  a: any;
  b: any;
  constructor(a: any, b: any) {
    this.a = a;
    this.b = b;
  }
}

async function awaits(): Promise<void> {
  show("call", list(step("a"), await step("b"), step("c"), await step("d"), step("e")));
  show("new", new Pair(step("a"), await step("b")));
  show("array", [step("a"), await step("b"), step("c")]);
  show("object", { a: step("a"), b: await step("b") });
  show("binary", step("a", 1) + (await step("b", 2)) * step("c", 3));
  show("compare", step("a", 1) < (await step("b", 2)));
  show("template", `${step("a")}-${await step("b")}`);
  show("nested", list(step("a"), [step("b"), await step("c")], step("d")));

  let i = 1;
  show("local", i + (await (i = 5)));
  let total = 0;
  const add = async (n: number) => {
    total += await n;
  };
  await Promise.all([add(1), add(2)]);
  show("compound", total);

  const source = { a: 1 };
  let a: any;
  list((source.a = 2), ({ a = await 0 } = source));
  show("pattern", a);
}

function* yields(): any {
  show("yield call", list(step("a"), yield step("b"), step("c")));
  show("yield binary", step("a", 1) + (yield step("b")));
  const source = { a: 1 };
  let a: any;
  list((source.a = 2), ({ a = yield 0 } = source));
  show("yield pattern", a);
}

async function* both(): any {
  show("await and yield", list(step("a"), await step("b"), yield step("c"), step("d")));
}

async function main(): Promise<void> {
  await awaits();
  const it = yields();
  for (let r = it.next(); !r.done; r = it.next(7));
  const ait = both();
  await ait.next();
  await ait.next("sent");
}
main();
