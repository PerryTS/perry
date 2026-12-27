// `f(...args)` where `f` is a local that holds one known function: the call
// reads the parameters from the array and enters that function. Cases that
// need another route (a rest parameter, `arguments`, two possible functions,
// a source that is no dense array) must take it.
const run = (): void => {
  const three = (a?: any, b?: any, c?: any): string => `${String(a)}|${String(b)}|${String(c)}`;
  const none = (): string => "none";
  const defaults = (a: any = "da", b: any = a + "!"): string => `${a}|${b}`;
  const sum = (a: number, b: number, c: number): number => a + b + c;
  const self = function (this: any, a: any): string {
    return `${this === undefined}|${a}`;
  };
  const calls: [string, any[]][] = [
    ["exact", [1, 2, 3]],
    ["fewer", [1]],
    ["more", [1, 2, 3, 4, 5]],
    ["empty", []],
    ["hole", [1, , 3]],
    ["mixed", ["s", null, true]],
  ];
  for (const [name, list] of calls) {
    console.log(name, three(...list), three(0, ...list), three(...list, "z"), three(0, ...list, "z"));
    console.log(name, none(...(list as [])), defaults(...list), self(...(list as [any])), sum(...(list as [number, number, number])));
  }

  // The other route.
  const rest = (a: any, ...r: any[]): string => `${a}|${r.length}|${r.join()}`;
  const args = function (): string {
    return `${arguments.length}|${Array.from(arguments).join()}`;
  };
  console.log(rest(...([1, 2, 3] as [any])), (args as any)(...[1, 2]), three(...[1], ...[2, 3]), three(...new Set([1, 2])));
  const pick = (first: boolean): string => {
    const f: any = first ? three : defaults;
    return f(...["p", "q"]);
  };
  console.log(pick(true), pick(false));

  // A later argument that changes the list runs after the iteration.
  const list: any[] = [1, 2];
  console.log(three(...list, list.push(3)), list.length);

  // The function is read before the arguments, and before its binding is
  // initialized the call throws.
  let changing = (a: any): string => `first ${a}`;
  console.log(changing(...([((changing = (a: any): string => `second ${a}`), 1)] as [any])));
  console.log(changing(...([2] as [any])));
  try {
    (early as any)(...[1]);
  } catch (e) {
    console.log((e as Error).name);
  }
  const early = (a: any): any => a;

  // Captures, recursion, and functions that return a promise or a generator.
  let count = 0;
  const captured = (a: number, b: number): number => (count += a * b);
  for (let i = 0; i < 100; i++) captured(...([i, 2] as [number, number]));
  console.log(count);
  const down = (n: number, acc: number): number => (n === 0 ? acc : down(...([n - 1, acc + n] as [number, number])));
  console.log(down(...([200, 0] as [number, number])));
  const later = async (a: number, b: number): Promise<number> => a + b;
  later(...([1, 2] as [number, number])).then((v) => console.log("async", v));
  const steps = function* (a: number, b: number): Generator<number> {
    yield a;
    yield b;
  };
  console.log([...steps(...([5, 6] as [number, number]))].join());

  // A local bound to a declaration, and a parameter that is always one function.
  const alias = named;
  console.log(alias(...([1, 2] as [number, number])), alias(...([1] as unknown as [number, number])));
  // A `switch` can skip the declaration: the read of the local then throws.
  const skipped = (at: number): any => {
    switch (at) {
      case 0:
        const local = named;
        return local(...([3, 4] as [number, number]));
      default:
        return local!(...([5, 6] as [number, number]));
    }
  };
  for (const at of [0, 1]) {
    try {
      console.log(skipped(at));
    } catch (e) {
      console.log((e as Error).name);
    }
  }
  const apply = (cb: (...a: any[]) => any, values: any[]): any => cb(...values);
  console.log(apply(three, [1, 2]), apply(three, [1, 2, 3, 4]));
};
function named(a: number, b: number): string {
  return `${a}+${b}`;
}
run();
export {};
