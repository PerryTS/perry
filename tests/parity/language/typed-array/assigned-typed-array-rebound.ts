// A typed array bound by an assignment is the binding's value at each access:
// another function, a branch or an earlier iteration may have assigned it.
function closureShorter() {
  let v = new Uint8Array(1);
  const f = (n: number) => { v = new Uint8Array(n); };
  v = new Uint8Array(100);
  f(3);
  for (let i = 0; i < 100; i++) v[i] = 5;
  return v.join();
}
function closureLonger() {
  let v = new Uint8Array(1);
  const f = (n: number) => { v = new Uint8Array(n); };
  v = new Uint8Array(4);
  f(200);
  let s = 0;
  for (let i = 0; i < 200; i++) v[i] = 1;
  for (let i = 0; i < 200; i++) s += v[i];
  return `${s} ${v.length}`;
}
function closureCollects() {
  let v = new Uint8Array(1);
  let keep: any[] = [];
  const f = (n: number) => {
    v = new Uint8Array(n);
    for (let k = 0; k < 2000; k++) keep = [k, new Uint8Array(100000)];
  };
  v = new Uint8Array(100000);
  f(3);
  for (let i = 0; i < 100000; i++) v[i] = 5;
  return `${v.join()} ${keep.length}`;
}
function closureBuffer() {
  let v = Buffer.alloc(1);
  const f = (n: number) => { v = Buffer.alloc(n); };
  v = Buffer.alloc(100);
  f(3);
  for (let i = 0; i < 100; i++) v[i] = 5;
  return v.join();
}
function closureWide() {
  let v = new Float64Array(1);
  const f = (n: number) => { v = new Float64Array(n); };
  v = new Float64Array(100);
  f(3);
  for (let i = 0; i < 100; i++) v[i] = 5;
  return v.join();
}
function branch(c: boolean) {
  let v = new Uint8Array(4);
  for (let i = 0; i < 4; i++) v[i] = i + 1;
  if (c) v = new Uint8Array(12);
  let s = 0;
  for (let i = 0; i < 12; i++) s += v[i] ?? 100;
  return `${v.length} ${s}`;
}
function backEdge() {
  let v = new Uint8Array(1);
  const out: number[] = [];
  v = new Uint8Array(4);
  for (let k = 0; k < 3; k++) {
    let s = 0;
    for (let i = 0; i < 12; i++) s += v[i] ?? 100;
    out.push(v.length, s);
    v = new Uint8Array(k === 0 ? 60 : 2);
    v[1] = k + 1;
  }
  return out.join();
}
for (let round = 0; round < 2; round++) {
  console.log(closureShorter());
  console.log(closureLonger());
  console.log(closureCollects());
  console.log(closureBuffer());
  console.log(closureWide());
  console.log(branch(false), branch(true), branch(round === 1));
  console.log(backEdge());
}

let top = new Uint8Array(1);
const rebind = (n: number) => { top = new Uint8Array(n); };
top = new Uint8Array(100);
rebind(3);
for (let i = 0; i < 100; i++) top[i] = 5;
console.log(top.join());
