// `!` evaluates its operand once, whatever number form the operand has.
let calls = 0;
function next(): number {
  calls++;
  return calls;
}
function show(label: string, result: unknown): void {
  console.log(label, result, "calls", calls);
  calls = 0;
}

function run(a: number): void {
  show("or", !(a | next()));
  show("and", !(a & next()));
  show("xor", !(a ^ next()));
  show("shl", !(a << next()));
  show("shr", !(a >>> next()));
  show("bitnot", !~next());
  show("double", !!(a | next()));
  show("conditional", !(a & next()) ? 1 : 2);
  if (!(a & next())) show("if", true);
  else show("if", false);
  let x = 1.5;
  show("assignment", !(x = next() - 1));
  console.log(x);
}
run(0);
run(1);
run(2);

function edges(values: number[]): void {
  for (const v of values) {
    const d = v * 1;
    console.log(!d, !!d, !(v | 0), !(v >>> 0));
  }
}
edges([0, -0, NaN, 1, -1, 0.5, Infinity, 4294967296, 2147483648]);
