// A record born after a collection can have the addresses of an earlier one that
// was serialized several times, its string included: each gives its own text.
function wrong(size: number, list: boolean): number {
  const head = "x".repeat(size);
  let count = 0;
  for (let i = 0; i < 200000; i++) {
    const text = head + (1000000 + i);
    const record: any = list ? { id: 1, list: [text] } : { id: 1, text };
    const calls = i % 20000 === 19 ? 6 : 1;
    let got = "";
    for (let n = 0; n < calls; n++) got = JSON.stringify(record);
    if (got.indexOf(text) < 0) count++;
  }
  return count;
}
for (const list of [false, true]) {
  for (const size of [8, 120]) console.log(list, size, wrong(size, list));
}
