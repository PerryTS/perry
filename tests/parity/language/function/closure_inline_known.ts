// R-CLOSURE-INLINE: known closure bodies that cannot throw, called directly
// and through the dispatcher; a closure writing captured state the caller
// reads after the call; closures that allocate.
function run(n: number): string {
  let count = 0;
  let last: any = null;
  function bump(): void {
    count++;
  }
  function pair(x: number): { a: number; b: number } {
    return { a: x, b: x + 1 };
  }
  function keep(x: number): void {
    last = [x, x * 2];
  }
  let s = 0;
  for (let i = 0; i < n; i++) {
    bump();
    const p = pair(i);
    s += p.a + p.b;
    keep(i);
  }
  const fns: Array<() => void> = [bump];
  fns[0]();
  return [s, count, last[1], bump.name, pair.length, String(keep).length > 0].join(",");
}
console.log(run(1000));
