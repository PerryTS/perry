// A loop whose bound or callee is a `const` that the compiler knows has a copy
// that does not read the variable. The read still happens in the first round:
// it throws until the declaration has run.
type Item = { x: number };
const attempt = (run: () => unknown): string => {
  try {
    return String(run());
  } catch (error) {
    return (error as Error).name;
  }
};
function numericDouble(value: number): number {
  return value * 2;
}
const numbers = (length: number): Float64Array => {
  const a = new Float64Array(length);
  for (let i = 0; i < length; i++) a[i] = i;
  return a;
};

function outerBound(op: number, items: Item[]): number {
  switch (op) {
    case 0:
      const ROUNDS = 50;
    case 1:
      for (let r = 0; r < ROUNDS; r++) {
        for (let i = 0; i < 256; i++) {
          const o = items[i];
          o.x = r + i;
        }
      }
  }
  return items[255].x;
}
function nestedBound(op: number): number {
  const a = numbers(4096);
  let sum = 0;
  switch (op) {
    case 0:
      const WIDTH = 64;
    case 1:
      for (let i = 0; i < 64; i++) {
        for (let j = 0; j < WIDTH; j++) {
          sum += a[i * 64 + j];
        }
      }
  }
  return sum;
}
// A loop without a round does not read the bound of the loop inside it.
function noRound(op: number, rounds: number): number {
  const a = numbers(64);
  let sum = 0;
  switch (op) {
    case 0:
      const WIDTH = 8;
    case 1:
      for (let i = 0; i < rounds; i++) {
        for (let j = 0; j < WIDTH; j++) {
          sum += a[i * 8 + j];
        }
      }
  }
  return sum;
}
function callee(): string {
  const a = numbers(64);
  const b = new Float64Array(64);
  const apply = (count: number): number => {
    for (let i = 0; i < count; i++) {
      b[i] = f(a[i]);
    }
    return b[63];
  };
  const early = `${attempt(() => apply(0))} ${attempt(() => apply(64))}`;
  const f = numericDouble;
  return `${early} ${apply(64)}`;
}
function calleeInCase(op: number): number {
  const a = numbers(64);
  const b = new Float64Array(64);
  switch (op) {
    case 0:
      const f = numericDouble;
    case 1:
      for (let i = 0; i < 64; i++) {
        b[i] = f(a[i]);
      }
  }
  return b[63];
}
// Each execution of the switch declares its constants again.
function eachSwitch(ops: number[]): string {
  const a = numbers(64);
  return ops.map((op) => attempt(() => nestedAgain(a, op))).join("/");
}
function nestedAgain(a: Float64Array, op: number): number {
  let sum = 0;
  for (let round = op; round >= 0; round--) {
    switch (round) {
      case 1:
        const WIDTH = 8;
      case 0:
        for (let i = 0; i < 8; i++) {
          for (let j = 0; j < WIDTH; j++) {
            sum += a[i * 8 + j];
          }
        }
    }
  }
  return sum;
}

const results: string[] = [];
for (const op of [0, 1]) {
  const items: Item[] = Array.from({ length: 256 }, () => ({ x: -1 }));
  results.push(`${attempt(() => outerBound(op, items))} ${items[0].x} ${items[255].x}`);
  results.push(attempt(() => nestedBound(op)));
  results.push(attempt(() => noRound(op, 0)), attempt(() => noRound(op, 8)));
  results.push(attempt(() => calleeInCase(op)));
}
results.push(callee(), eachSwitch([0, 1]));
console.log(results.join(", "));
export {};
