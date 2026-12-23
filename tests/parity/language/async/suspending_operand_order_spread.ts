// Operands to the left of an `await` or `yield` are evaluated before it in
// spread calls, spread array literals and calls the runtime implements too. A
// spread is iterated where it stands.

const log: string[] = [];
function step(name: string, value: any = name): any {
  log.push(name);
  return value;
}
function show(name: string, ...values: any[]): void {
  console.log(name, JSON.stringify(values), log.join(","));
  log.length = 0;
}
const list = (...items: any[]): any[] => items;
function* items(): any {
  log.push("start");
  yield 1;
  log.push("end");
}
class Base {
  values: any[];
  constructor(...values: any[]) {
    this.values = values;
  }
  join(...values: any[]): string {
    return values.join("+");
  }
  static of(...values: any[]): string {
    return values.join("*");
  }
}
class Derived extends Base {
  async viaSuper(): Promise<string> {
    return super.join(step("a"), await step("b"));
  }
  async viaSuperSpread(): Promise<string> {
    return super.join(...[step("a")], await step("b"));
  }
}

async function patterns(): Promise<void> {
  let source: any;
  let a: any;
  const set = (value: any): any => {
    log.push("set");
    source.a = value;
    return value;
  };
  source = { a: 1 };
  list(...[set(2)], ({ a = await 0 } = source));
  show("spread call pattern", a);
  source = { a: 1 };
  const largest = Math.max(set(2), ({ a = await 0 } = source).a);
  show("native call pattern", a, largest);
  source = { a: 1 };
  const array = [...[set(2)], ({ a = await 0 } = source)];
  show("spread array pattern", a, array.length);
  source = { a: 1 };
  Object.assign(set({}), ({ a = await 0 } = source));
  show("assign pattern", typeof a);
}

async function awaits(): Promise<void> {
  show("spread call", list(...[step("a")], step("b"), await step("c"), ...[step("d")]));
  show("spread array", [...[step("a")], , step("b"), await step("c")]);
  show("iterated first", list(...items(), await step("b")));
  show("array iterated first", [...items(), await step("b")]);
  const xs = [1];
  show("copied", list(...xs, await xs.push(2)));
  show("math", Math.max(step("a", 1), await step("b", 2)), Math.hypot(step("c", 3), await step("d", 4)));
  show("date", new Date(step("a", 2020), await step("b", 1), 1).getMonth());
  show("static", Base.of(step("a"), await step("b")));
  show("new spread", new Base(...[step("a")], await step("b")).values);
  show("super", await new Derived().viaSuper());
  show("super spread", await new Derived().viaSuperSpread());
}

// The callee, or the receiver of a method, runs before the arguments.
async function callees(): Promise<void> {
  const fn = (name: string): any => step(name, list);
  const object = (name: string): any => step(name, { m(...xs: any[]) { return [this === last, ...xs]; }, in: { m: list } });
  let last: any;
  const kept = (name: string): any => (last = object(name));
  show("callee", fn("f")(step("a"), await step("b")));
  show("callee spread", fn("f")(...[step("a")], await step("b")));
  show("callee awaited", (await fn("f"))(step("a"), await step("b")));
  show("callee chosen", (step("c", true) ? fn("f") : fn("g"))(step("a"), await step("b")));
  show("receiver", kept("o").m(step("a"), await step("b")));
  show("receiver spread", kept("o").m(...[step("a")], await step("b")));
  show("receiver path", object("o").in.m(step("a"), await step("b")));
  show("receiver key", object("o")[step("k", "m")](step("a"), await step("b")).length);
  show("optional", kept("o")?.m(step("a"), await step("b")));
  show("new", new (step("c", Base))(step("a"), await step("b")).values);
  show("native", step("s", "x").padStart(step("n", 3), await step("p", "-")));
  show("array", [step("a", 1), 2].concat(step("b", 3), await step("c", 4)));
  try {
    list(...(null as any), step("a"), await step("b"));
  } catch (error: any) {
    show("null spread", error.name);
  }
  try {
    step("u", undefined)(step("a"), await step("b"));
  } catch (error: any) {
    show("no function", error.name);
  }
}

function* yields(): any {
  show("yield callee", step("f", list)(step("a"), yield step("b")));
  show("yield receiver", step("o", { m: list }).m(step("a"), yield step("b")));
  show("yield spread", list(...items(), yield step("b"), step("c")));
  show("yield math", Math.min(step("a", 1), yield step("b")));
}

async function main(): Promise<void> {
  await patterns();
  await awaits();
  await callees();
  const it = yields();
  for (let r = it.next(); !r.done; r = it.next(7));
}
main();
