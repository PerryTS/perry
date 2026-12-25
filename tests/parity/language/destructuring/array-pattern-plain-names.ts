// An array pattern that holds only names checks an ordinary array once and then
// reads its elements. An array that fails the check, and every other iterable,
// goes through the iterator protocol and has to bind the same values.

function three([x, y, z]: any): string {
  return `${String(x)},${String(y)},${String(z)}`;
}
function edges(source: any): string {
  const [first, , third] = source;
  return `${String(first)},${String(third)}`;
}
function reassigned(source: any): number {
  let [x, y] = source;
  x += 10;
  y *= x;
  return x + y;
}
const show = (label: string, value: unknown): void => console.log(label, value);

show("numbers", three([1, 2, 3]));
show("mixed", three(["a", { b: 1 }, null]));
show("longer", three([1, 2, 3, 4]));
show("shorter", three([1]));
show("empty", three([]));
show("hole", three([1, , 3]));
show("undefined element", three([undefined, 2, undefined]));
show("elision", edges([1, 2, 3]));
show("elided hole", edges([1, , 3]));
show("reassigned", reassigned([1, 2]));

// Arrays that changed after their birth.
const grown: any[] = [];
for (let i = 0; i < 40; i++) grown.push(i);
show("grown", three(grown));
grown.length = 2;
show("truncated", three(grown));
const shifted = [0, 1, 2, 3];
shifted.shift();
show("shifted", three(shifted));
shifted.unshift("new" as any);
show("unshifted", three(shifted));
const deleted = [1, 2, 3];
delete deleted[1];
show("deleted", three(deleted));
const sparse: any[] = [];
sparse[100000] = 1;
sparse[0] = "s";
show("sparse", three(sparse));
const getter: any = [1, 2, 3];
Object.defineProperty(getter, 1, { get: () => "got" });
show("getter", three(getter));
show("frozen", three(Object.freeze([1, 2, 3])));
class Sub extends Array {}
show("subclass", three(Sub.from([1, 2, 3])));

// The same function over other iterables.
show("string", three("ab"));
show("set", three(new Set([1, 2, 3, 4])));
show("typed array", three(new Float32Array([1.5, 2.5, 3.5])));
show("arguments", (function (..._: number[]) { return three(arguments); })(7, 8, 9));
function* count(): Generator<number> {
  try {
    yield 1;
    yield 2;
    yield 3;
    yield 4;
  } finally {
    console.log("closed");
  }
}
show("generator", three(count()));
for (const bad of [null, undefined, 1, {}]) {
  try {
    three(bad);
    show("no error", bad);
  } catch (error) {
    show("throws", (error as Error).constructor.name);
  }
}

// The elements outlive the array, and a pattern in a loop starts over.
function churn(): string {
  let last = "";
  for (let i = 0; i < 20000; i++) {
    const [label, box] = [`n${i}`, { i }].concat([]) as [string, { i: number }];
    last = label + box.i;
  }
  return last;
}
show("churn", churn());
function changing(sources: any[]): string {
  const seen: string[] = [];
  for (const [a, b] of sources) seen.push(`${String(a)}:${String(b)}`);
  return seen.join(" ");
}
show("changing", changing([[1, 2], "xy", [3], new Set([4, 5]), [6, 7, 8]]));

// A name that other code reads between two iterator steps.
function observed(): string {
  const seen: unknown[] = [];
  const source = {
    [Symbol.iterator]() {
      let step = 0;
      return {
        next() {
          if (step === 1) seen.push(peek());
          return { value: step++, done: false };
        },
      };
    },
  };
  const peek = (): unknown => first;
  const [first, second] = source as unknown as number[];
  return `${seen.join()} ${first} ${second}`;
}
show("observed", observed());
