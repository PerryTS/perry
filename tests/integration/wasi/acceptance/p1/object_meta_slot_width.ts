// wasm32: an object's metadata pointer is four bytes at header offset 12,
// after a padding word at offset 8 that objects born in the runtime (JSON.parse,
// Object.assign) never write. A for-in over such an object whose own keys live
// in the metadata record's overflow table (computed-key adds after a delete)
// must read the pointer at its own offset and width: an eight-byte read at
// offset 8 took stale padding for the record's address and faulted. The array
// churn leaves a nonzero low half (the double 0.1 + j + i) in the nursery for
// the next objects to be born over.
function key(name: string): string { return name; }

function churn(n: number): number {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const a: number[] = [];
    for (let j = 0; j < 64; j++) a.push(0.1 + j + i);
    sum += a[3];
  }
  return sum;
}

function total(o: any): number {
  let sum = 0;
  for (const k in o) sum += o[k];
  return sum;
}

let all = 0;
for (let round = 0; round < 24; round++) {
  churn(1000);
  const o: any = JSON.parse('{"x":1,"a":1}');
  o[key("m")] = 2;
  o[key("n")] = 3;
  delete o.x;
  all += total(o);
}
console.log(all);
