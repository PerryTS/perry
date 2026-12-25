// Array patterns of names in a program that can change how an array iterates:
// every pattern here runs the iterator steps. The patterns that check the array
// once are in array-pattern-plain-names.ts.
const show = (label: string, value: unknown): void => console.log(label, value);

function three([x, y, z]: any): string {
  return `${String(x)},${String(y)},${String(z)}`;
}
show("numbers", three([1, 2, 3]));
show("hole", three([1, , 3]));
const getter: any = [1, 2, 3];
Object.defineProperty(getter, 1, { get: () => "got" });
show("getter", three(getter));
const own: any = [1, 2, 3];
own[Symbol.iterator] = function* () { yield "own"; };
show("own iterator", three(own));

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
