// A defaulted parameter that a closure captures: `undefined` reaches the
// binding at entry, and the default replaces it before anything else reads it.
function captured(n: number = 42): () => number {
  return () => n;
}
console.log("missing:", captured()());
console.log("undefined:", captured(undefined)());
console.log("passed:", captured(99)());

const arrow = (n: number = 7) => () => n;
console.log("arrow:", arrow()(), arrow(2)());

function counter(n: number = 10): () => number {
  return () => ++n;
}
const counted = counter();
counted();
console.log("written by the closure:", counted(), counter(1)());

function bits(n: number = 5): () => number {
  n = (n + 1) | 0;
  return () => {
    n = (n + 1) | 0;
    return n;
  };
}
console.log("written by both:", bits()(), bits(20)());

class Box {
  size: number;
  constructor(size: number = 3) {
    this.size = [1, 2].map(() => size)[1];
  }
  scaled(by: number = 4): () => number {
    return () => this.size * by;
  }
  static of(n: number = 8): () => number {
    return () => n;
  }
}
console.log("class:", new Box().scaled()(), new Box(5).scaled(2)(), Box.of()(), Box.of(1)());

function later(a: number = 1, b: number = a + 1): () => number {
  return () => a * 100 + b;
}
console.log("default from a parameter:", later()(), later(3)(), later(undefined, 9)());

// Every value the callback stores is an int32.
function masked(n: number = 5): number {
  let sum = 0;
  [1, 2].forEach(() => {
    n = n & 7;
    sum += n;
  });
  return sum;
}
console.log("int32 cell:", masked(), masked(6), masked(undefined));

function counted2(n: number = 5): string {
  const before = arguments.length;
  const read = () => n;
  return `${read()} ${before} ${arguments[0]}`;
}
console.log("beside arguments:", counted2(), counted2(3), counted2(undefined));

function text(s: string = "none", on: boolean = true, at: { x: number } = { x: 1 }): () => string {
  return () => `${s} ${on} ${at.x}`;
}
console.log("other kinds:", text()(), "|", text("a", false, { x: 2 })());

function pattern({ n = 4 }: { n?: number } = {}, extra?: number): () => string {
  return () => `${++n} ${extra}`;
}
console.log("pattern and optional:", pattern()(), pattern({ n: 1 }, 2)());

// The body that applies an async function's default captures the parameter.
async function resumed(n: number = 5): Promise<number> {
  await null;
  n++;
  return n;
}
async function mapped(n: number = 5, m: number = n + 1): Promise<number> {
  await null;
  return [1].map(() => n * 10 + m)[0];
}
const asyncArrow = async (n: number = 5) => {
  await null;
  return () => n;
};
class Later {
  async get(n: number = 5): Promise<number> {
    const read = () => n;
    await null;
    return read();
  }
  *steps(n: number = 5): Generator<number> {
    const read = () => n;
    yield read();
    n++;
    yield read();
  }
}
console.log("generator:", [...new Later().steps()], [...new Later().steps(1)]);
(async () => {
  console.log("async:", await resumed(), await resumed(1), await mapped(), await mapped(1, 2));
  console.log("async arrow:", (await asyncArrow())(), (await asyncArrow(2))());
  console.log("async method:", await new Later().get(), await new Later().get(1));
})();
