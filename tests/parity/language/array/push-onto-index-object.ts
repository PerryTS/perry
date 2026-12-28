// `push` on a value declared as an array that is an ordinary object with index
// keys. It has no `push`, wherever the variable lives, and no key is added.
function build(n: number): any {
  const o: any = {};
  for (let i = 0; i < n; i++) o[i] = i;
  return o;
}
function attempt(name: string, o: any, push: () => unknown): void {
  let result = 'no throw';
  try {
    push();
  } catch (e) {
    result = (e as Error).constructor.name;
  }
  console.log(name, result, JSON.stringify(o));
}

let moduleValue: number[] = [];
function onParameter(a: number[]): void {
  attempt('parameter', a, () => 0);
  try {
    a.push(7);
    console.log('no throw');
  } catch (e) {
    console.log((e as Error).constructor.name, JSON.stringify(a));
  }
}
function onCaptured(n: number): void {
  const a: number[] = build(n);
  const add = (v: number): number => a.push(v);
  attempt('captured', a, () => add(7));
}
function onReassigned(n: number): void {
  let a: number[] = [];
  const add = (v: number): number => a.push(v);
  add(1);
  a = build(n);
  attempt('reassigned', a, () => add(7));
}
function onReplacedByArgument(n: number): void {
  let a: number[] = build(n);
  const before = a;
  const replace = (): number => {
    a = [9];
    return 7;
  };
  attempt('replaced', before, () => a.push(replace()));
  console.log(JSON.stringify(a));
}
function onObjects(n: number): void {
  const a: { x: number }[] = build(n);
  const add = (v: { x: number }): number => a.push(v);
  attempt('objects', a, () => add({ x: 1 }));
}
for (const n of [3, 5, 40]) {
  onParameter(build(n));
  onCaptured(n);
  onReassigned(n);
  onReplacedByArgument(n);
  onObjects(n);
  moduleValue = build(n);
  attempt('module', moduleValue, () => moduleValue.push(7));
}

// An Array subclass keeps its elements in the same place, and does have `push`.
class Stack extends Array<number> {}
function onSubclass(): void {
  const a: number[] = new Stack();
  const add = (v: number): number => a.push(v);
  let sum = 0;
  for (let i = 0; i < 40; i++) sum += add(i);
  console.log('subclass', sum, a.length, a[39], a instanceof Stack);
}
onSubclass();
