// R-CLOSURE-SIG: closures called directly and through the dispatcher keep
// their results: int32, double, -0, NaN and non-Number returns.
function outer(n: number): number[] {
  let s = 0;
  let d = 0.5;
  function bit(): number {
    s = (s * 1103515245 + 12345) | 0;
    return (s >>> 16) & 1;
  }
  function half(): number {
    d = d * 1.5;
    return d;
  }
  function negz(x: number): number {
    return x * -0;
  }
  function nan(): number {
    return 0 / 0;
  }
  let acc = 0;
  let accd = 0;
  for (let i = 0; i < n; i++) {
    acc += bit();
    accd += half();
  }
  const z = negz(1);
  const arr: Array<() => number> = [];
  arr.push(bit);
  arr.push(half);
  arr.push(nan);
  let viaDispatch = 0;
  for (let i = 0; i < n; i++) viaDispatch += arr[0]();
  return [acc, accd, Object.is(z, -0) ? 1 : 0, 1 / z, Number.isNaN(nan()) ? 1 : 0, viaDispatch, arr[1](), arr[2]()];
}
console.log(outer(1000).join(","));

function mixed(flag: number): string {
  function pick(x: number): any {
    if (x > 2) return "big";
    return x | 0;
  }
  const out: any[] = [];
  for (let i = 0; i < 5; i++) out.push(pick(i + flag));
  return out.map((v) => typeof v + ":" + v).join(",");
}
console.log(mixed(0));

function maybeUndef(k: number): string {
  function f(x: number): any {
    if (x === 3) return;
    return x & 7;
  }
  let s = "";
  for (let i = 0; i < k; i++) s += String(f(i)) + " ";
  return s;
}
console.log(maybeUndef(6));
