// Writes at the start of a long array stay fast and correct when an element
// far past them already exists: after a push, a far store, or both.
const N = 1200000;
const M = 60000;

function sample(a: any[]): string {
  return [a.length, a[0], a[1], a[M - 1], a[M], a[N - 1], a[N], M in a, N in a].join(" ");
}

const pushed: any = new Array(N);
pushed.push(5);
for (let i = 0; i < M; i++) pushed[i] = i;
console.log("push, loop", sample(pushed));

const part: any = new Array(N);
part.push(5);
part.fill(1, 0, M);
console.log("push, fill part", sample(part));

const whole: any = new Array(N);
whole.push(5);
whole.fill(3);
console.log("push, fill all", sample(whole));

const far: any = new Array(N);
far[M + 5] = "far";
for (let i = 0; i < M; i++) far[i] = i;
console.log("far store, loop", sample(far), far[M + 5], Object.keys(far).length);
for (let i = M; i < M + 10; i++) if (!(i in far)) far[i] = -i;
console.log("over it", far.slice(M, M + 11).join());

const accessor: any = new Array(N);
let reads = 0;
Object.defineProperty(accessor, 3000, { get() { reads++; return "got"; }, enumerable: true, configurable: true });
for (let i = 0; i < 6000; i++) if (i !== 3000) accessor[i] = i;
console.log("accessor", accessor[2999], accessor[3000], accessor[3001], reads);

const named: any = new Array(N);
named.push("end");
named.label = "kept";
for (let i = 0; i < 6000; i++) named[i] = i;
console.log("named", named.label, named[5999], named[N], Object.keys(named).slice(-2).join());

const down: any = new Array(N);
for (let i = 9000; i >= 0; i--) down[i] = i;
let sum = 0;
for (let i = 0; i <= 9000; i++) sum += down[i];
console.log("downwards", sum, down[9001], Object.keys(down).length);

// A far element keeps its attributes and its value when the loop reaches it.
const FAR = 5000;
const described: [string, PropertyDescriptor][] = [
  ["read-only", { value: 7, writable: false, enumerable: true, configurable: true }],
  ["hidden", { value: 8, writable: true, enumerable: false, configurable: true }],
  ["fixed", { value: 9, writable: true, enumerable: true, configurable: false }],
  ["accessor", { get: () => "got", enumerable: false, configurable: true }],
];
for (const [name, descriptor] of described) {
  const a: any = new Array(N);
  Object.defineProperty(a, FAR, descriptor);
  a[FAR + 7000] = "plain";
  const show = (at: string) => {
    const d: any = Object.getOwnPropertyDescriptor(a, FAR);
    console.log(name, at, a[FAR], a[FAR + 7000], d && [d.value, d.writable, d.enumerable, d.configurable].join());
  };
  for (let i = 0; i < FAR; i++) a[i] = i;
  show("reached");
  for (let i = FAR + 1; i < FAR + 7000; i++) a[i] = i;
  show("passed");
  console.log(Reflect.set(a, FAR, "new"), Reflect.deleteProperty(a, FAR), FAR in a);
  show("changed");
  console.log(Object.keys(a).length, a.indexOf(FAR + 1), a.length);
}

// Attributes on a near element do not affect plain far ones.
const near: any = new Array(N);
Object.defineProperty(near, 3, { value: "near", writable: false, enumerable: true, configurable: true });
near[FAR] = "far";
for (let i = 0; i < FAR + 3000; i++) if (i !== 3 && i !== FAR) near[i] = i;
console.log("near", near[3], near[FAR], near[FAR + 1], Object.keys(near).length, Reflect.set(near, 3, 1), near[3]);

// An accessor far away stays an own key when the array is filled over it.
for (const enumerable of [true, false]) {
  const a: any = new Array(N);
  Object.defineProperty(a, FAR, { get: () => "got", enumerable, configurable: true });
  for (let i = 0; i < FAR; i++) a[i] = i;
  for (let i = FAR + 1; i < FAR + 3000; i++) a[i] = i;
  const looped: string[] = [];
  for (const key in a) looped.push(key);
  const keys = Object.keys(a);
  const entry = Object.entries(a).find(([key]) => key === String(FAR));
  console.log("accessor", enumerable, keys.length, keys.includes(String(FAR)), keys[FAR], looped.length, looped[FAR]);
  console.log(Object.values(a).length, Object.values(a)[FAR], entry, FAR in a, Object.hasOwn(a, FAR), a.indexOf("got"));
}
