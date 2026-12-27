// Objects a spread passes to a local function survive collections in its body,
// and so does the list when a later argument collects.
const run = (): void => {
  const keep = (a: { v: number }, b: { v: number }): number => {
    let junk: any[] = [];
    for (let i = 0; i < 2000; i++) junk = [{ i }, ...junk.slice(0, 3)];
    return a.v + b.v + junk.length;
  };
  let total = 0;
  for (let i = 0; i < 100; i++) total += keep(...([{ v: i }, { v: 1 }] as [any, any]));
  console.log(total);
  const churn = (n: number): number => {
    let junk: any[] = [];
    for (let i = 0; i < 2000; i++) junk = [{ i }, ...junk.slice(0, 3)];
    return n;
  };
  const three = (a: { v: number }, b: { v: number }, c?: number): number => a.v * 100 + b.v * 10 + (c ?? 0);
  let mixed = 0;
  for (let i = 0; i < 100; i++) mixed += three(...([{ v: i }, { v: 2 }] as [any, any]), churn(3));
  console.log(mixed);
};
run();
export {};
