// R-CLOSURE-SIG parameters: Number parameters of closures called directly;
// a closure called with numbers and with strings keeps boxed parameters;
// recursion; arguments; a call with too few arguments.
function run(n: number): string {
  function add(a: number, b: number): number {
    return (a + b) | 0;
  }
  function scale(a: number): number {
    return a * 0.25;
  }
  function both(a: any, b: any): any {
    return a + b;
  }
  function fib(k: number): number {
    return k < 2 ? k : fib(k - 1) + fib(k - 2);
  }
  function args(a: number): number {
    return arguments.length + a;
  }
  function opt(a: number, b?: number): number {
    return b === undefined ? a : a + b;
  }
  let t = 0;
  let u = 0;
  for (let i = 0; i < n; i++) {
    t = add(t, i);
    u += scale(i);
  }
  const s1 = both(1, 2);
  const s2 = both("x", 3);
  const s3 = both(2.5, -1);
  return [t, u, s1, s2, s3, fib(20), args(5), opt(1, 2), opt(4)].join(",");
}
console.log(run(10000));

function clamp(n: number): string {
  function clampTo8bit(a: number): number {
    return a < 0 ? 0 : a > 255 ? 255 : a;
  }
  let s = 0;
  for (let i = -300; i < n; i += 7) s += clampTo8bit(i * 1.5);
  return String(s) + " " + clampTo8bit(-0) + " " + Object.is(clampTo8bit(-0), -0) + " " + clampTo8bit(NaN);
}
console.log(clamp(400));
