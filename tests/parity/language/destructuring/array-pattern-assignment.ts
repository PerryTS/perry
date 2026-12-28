// `[a, b] = p` and patterns with defaults check an ordinary array once and then
// read its elements. An array that fails the check, and every other source, has
// to behave as in the iterator protocol.
// (`Object.defineProperty`, a `Symbol.iterator` member and a store under a
// computed key can turn the single check off for the whole program, so this one
// has none of them.)

const show = (label: string, ...values: unknown[]): void => console.log(label, ...values);

function assign(source: any): string {
  let a: any = "a0";
  let b: any = "b0";
  try {
    [a, b] = source;
  } catch (error) {
    return `${String(a)},${String(b)} threw ${(error as Error).message}`;
  }
  return `${String(a)},${String(b)}`;
}
let defaults = 0;
const next = (): string => `d${defaults++}`;
function withDefaults(source: any): string {
  const [a = 1, , b = next(), c = a] = source;
  return `${String(a)},${String(b)},${String(c)}`;
}
function assignDefaults(source: any): string {
  let a: any;
  let b: any;
  [a = next(), b = a] = source;
  return `${String(a)},${String(b)}`;
}
const getter: any = [1, 2, 3, 4];
getter.__defineGetter__(1, () => "got");
getter.__defineGetter__(2, () => undefined);
const truncated: any[] = [];
for (let i = 0; i < 40; i++) truncated.push(i);
truncated.length = 1;
function* failing(count: number): Generator<number> {
  try {
    for (let step = 0; step < count; step++) yield step;
    throw new Error("step");
  } finally {
    console.log("closed");
  }
}
const sources: [string, () => any][] = [
  ["numbers", () => [1, 2, 3, 4]],
  ["mixed", () => ["s", null, { toString: () => "o" }, NaN]],
  ["undefined", () => [undefined, undefined, undefined, undefined]],
  ["NaN", () => [NaN, NaN, NaN, NaN]],
  ["short", () => [7]],
  ["empty", () => []],
  ["holes", () => [, 1, , 3]],
  ["getter", () => getter],
  ["truncated", () => truncated],
  ["string", () => "xyzw"],
  ["fails at 1", () => failing(1)],
  ["closes", () => failing(9)],
];
for (const [label, source] of sources) {
  for (const f of [assign, withDefaults, assignDefaults]) {
    try {
      show(label, f.name, f(source()));
    } catch (error) {
      show(label, f.name, "threw", (error as Error).message);
    }
  }
}

// A default that changes the array before the next pull.
function changingDefault(source: any[]): string {
  const [a = ((source[1] = "changed"), "default"), b] = source;
  return `${a},${b}`;
}
show("changing default", changingDefault([undefined, "old"]), changingDefault([1, "old"]));

// Arrays that end before the pattern does.
const names = (source: any): string => {
  const [a, b, c = b, d] = source;
  return [a, b, c, d].map(String).join();
};
show("short names", names([]), names([1]), names([1, 2]), names([1, 2, undefined]));
function lateDefault(source: any): string {
  let a: any = "before";
  let b: any;
  try {
    [a, b = late] = source;
  } catch (error) {
    return `${a} ${(error as Error).constructor.name}`;
  }
  let late = 1;
  return `${a},${b},${late}`;
}
show("late default", lateDefault([1]), lateDefault([1, 2]), lateDefault("x"));

// A setter that changes the array between two reads.
{
  const log: string[] = [];
  const source: any[] = [1, 2];
  const o: any = {
    set first(value: number) {
      log.push(`first=${value}`);
      source[1] = "changed";
    },
    set second(value: number) {
      log.push(`second=${value}`);
    },
  };
  const target = (name: string): any => {
    log.push(name);
    return o;
  };
  [target("target 1").first, target("target 2").second] = source;
  show("targets", log.join(" "));
}

// Names that other code reads while the protocol runs.
let global: any = "g0";
let other: any = "o0";
function globals(source: any): string {
  [global, other] = source;
  return `${global},${other}`;
}
show("globals", globals([1, 2]), globals("xy"));
function captured(source: any): string {
  let a: any = "a0";
  let b: any = "b0";
  const read = (): string => `${a},${b}`;
  [a, b] = source(read);
  return read();
}
show("captured", captured(() => [1, 2]));
show(
  "captured",
  captured(function* (read: () => string): Generator<string> {
    yield "first";
    yield `after ${read()}`;
  }),
);
function closures(sources: any[]): string {
  const reads: (() => string)[] = [];
  for (const source of sources) {
    const [a = "da", b] = source;
    reads.push(() => `${a}${b}`);
  }
  return reads.map((read) => read()).join();
}
show("closures", closures([[1, 2], "xy", [undefined, 3], [4, 5]]));

// The write of a name in its dead zone throws, and the names before it stay.
function deadZone(source: any): string {
  let a: any = "before";
  try {
    [a, late] = source;
  } catch (error) {
    return `${a} ${(error as Error).constructor.name}`;
  }
  let late: any = 0;
  return `no error ${late}`;
}
show("dead zone", deadZone([1, 2]), deadZone([1]), deadZone("yz"));

// The source is one of the targets.
function overwrite(): string {
  let p: any = [1, 2];
  let q: any;
  [p, q] = p;
  return `${p},${q}`;
}
show("overwrite", overwrite());
function* inGenerator(source: any): Generator<unknown> {
  let a: any;
  let b: any;
  [a, b] = source;
  yield a;
  [a, b] = [b, a];
  yield `${a},${b}`;
  const [c = yield "default", d] = source;
  yield `${c},${d}`;
}
show("generator", ...inGenerator([1, 2]), ...inGenerator([undefined, 2]));
async function inAsync(source: any): Promise<string> {
  let a: any;
  let b: any;
  [a, b = await "awaited"] = source;
  await null;
  [a, b] = [b, a];
  return `${a},${b}`;
}
inAsync([1]).then((text) => show("async", text, "end"));
