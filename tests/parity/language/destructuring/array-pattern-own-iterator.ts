// Assignments and defaults over an array whose own or inherited
// `Symbol.iterator` is another one run that iterator, and close it.
const show = (label: string, ...values: unknown[]): void => console.log(label, ...values);

function assign(source: any): string {
  let a: any;
  let b: any;
  [a, b] = source;
  return `${String(a)},${String(b)}`;
}
function declare(source: any): string {
  const [a = "da", b] = source;
  return `${String(a)},${String(b)}`;
}
function deadZone(source: any): string {
  let a: any;
  try {
    [a, late] = source;
  } catch (error) {
    return `${String(a)} ${(error as Error).constructor.name}`;
  }
  let late: any = 0;
  return `no error ${late}`;
}

function* reversed(this: any[]): Generator<unknown> {
  try {
    for (let i = this.length - 1; i >= 0; i--) yield this[i];
  } finally {
    console.log("closed");
  }
}
const own: any = [1, 2, 3];
own[Symbol.iterator] = reversed;
const inherited: any = Object.setPrototypeOf([1, 2, 3], { [Symbol.iterator]: reversed });
for (const [label, source] of [["own", own], ["inherited", inherited]]) {
  show(label, assign(source), declare(source), deadZone(source));
}
