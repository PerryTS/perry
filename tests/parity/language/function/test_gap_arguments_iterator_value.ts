// ECMA-262 10.4.4.6 step 7: the own `@@iterator` of an arguments object,
// read as a value, is a function. Its own `valueOf` shortens the array.

const live: number[][] = [[]];
function sum(v: any): string {
  v.valueOf = () => {
    live[0].length = 1;
    return 1;
  };
  const h: any = { v };
  const a = [1, 2, 3, 4];
  live[0] = a;
  let s = 0;
  let n = 0;
  for (let i = 0; i < a.length; i++) {
    s += h.v * 1;
    n++;
  }
  return typeof v + " " + (v ? "truthy" : "falsy") + " " + s + " " + n;
}
function f(..._: any[]): any {
  return (arguments as any)[Symbol.iterator];
}
console.log(sum(f(1)));
