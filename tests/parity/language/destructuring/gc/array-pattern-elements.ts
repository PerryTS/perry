// The elements that an array pattern reads outlive the array, and stay live
// while its defaults allocate.
const show = (label: string, ...values: unknown[]): void => console.log(label, ...values);

function churn(): string {
  let label: any = "";
  let box: any = null;
  for (let i = 0; i < 20000; i++) {
    [label, box = { i: -1 }] = [`n${i}`, i % 3 ? { i } : undefined].concat([]) as any;
    [label, box] = [box, label];
  }
  return `${label.i} ${box}`;
}
show("churn", churn());

// Defaults that run no code, over arrays that end before the pattern does.
function quiet(source: any): string {
  const [a = "x", b = -1, c = null, d = [a, 2], e = {}, f = undefined] = source;
  return JSON.stringify([a, b, c, d, e, f]);
}
for (let length = 0; length < 8; length++) {
  const source: any[] = [];
  for (let i = 0; i < length; i++) source.push(i % 3 === 1 ? undefined : i);
  show("quiet", length, quiet(source));
}
show("quiet", quiet([, 1]), quiet("ab"), quiet(new Set([undefined, 2])));
const longer: any[] = [1, 2, 3];
longer.length = 5;
show("grown length", quiet(longer), quiet(new Array(3)));
