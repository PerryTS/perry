// String-literal locals and class-keys caches held across allocation-heavy
// code. Under the native root lowering both are rematerialized from their
// GC-root globals (`<mod>_.str.N.handle`, `@perry_class_keys_*`) instead of
// being relocated. A stale copy of either would print a wrong or empty
// literal here, or build instances over a forwarded keys array.

class Point {
  x: number;
  y: number;
  label: string;
  constructor(x: number, y: number, label: string) {
    this.x = x;
    this.y = y;
    this.label = label;
  }
}

class Tagged {
  kind: string;
  n: number;
  constructor(kind: string, n: number) {
    this.kind = kind;
    this.n = n;
  }
}

// `span` stays out of the heap until a call whose argument may be no number
// builds the object for it, from the function's class-keys cache (the slot
// this test rematerializes).
class Span {
  from: number;
  to: number;
  constructor(from: number, to: number) {
    this.from = from;
    this.to = to;
  }
  shifted(by: number): number {
    return this.from + this.to + by;
  }
}

function churn(n: number): number {
  let acc = 0;
  for (let i = 0; i < n; i++) {
    const o = { a: i, b: "s" + i, c: [i, i + 1] };
    acc = (acc + o.b.length + o.c.length) | 0;
  }
  return acc;
}

function run(round: number): string {
  var greeting = "hello-remat-literal";
  var sep = "::";
  const tail = "the-end";
  let mode = "idle";
  const pts: Point[] = [];
  const tags: Tagged[] = [];
  let sum = 0;
  const head = new Point(-1, -2, greeting);
  sum = (sum + churn(1500)) | 0;
  const first = new Tagged(tail, -1);
  for (let i = 0; i < 3000; i++) {
    pts.push(new Point(i, i * 2, greeting));
    if (i % 7 === 0) tags.push(new Tagged(tail, i));
    if (i % 500 === 0) {
      sum = (sum + churn(2000)) | 0;
      mode = "busy";
    }
  }
  let lens = 0;
  for (let i = 0; i < pts.length; i++) {
    lens += pts[i].label.length + pts[i].x - pts[i].y / 2;
  }
  let kinds = 0;
  for (let i = 0; i < tags.length; i++) {
    if (tags[i].kind === tail) kinds++;
  }
  sum = (sum + churn(1500)) | 0;
  const last = new Point(head.x, first.n, greeting);
  const keys = Object.keys(pts[round]).join(",") + "/" + Object.keys(last).join(",") + "/" + Object.keys(first).join(",");
  return greeting + sep + round + sep + lens + sep + sum + sep + kinds + sep + mode + sep + keys + sep + tail;
}

// Called once, before anything else collects: the literals are still in the
// nursery when `churn` runs its first copying minors, so they MOVE between the
// store into `banner` and the reads below it.
function setup(): string {
  var banner = "setup-banner-literal";
  const a = new Tagged(banner, 1);
  churn(30000);
  const b = new Point(3, 4, banner);
  churn(30000);
  const c = new Tagged("setup-tail", 2);
  return banner + "|" + a.kind + "|" + b.label + "|" + c.kind + "|" + Object.keys(b).join(",") + "|" + Object.keys(c).join(",");
}
console.log(setup());

const shifts: any[] = [1, "z", 2.5];
function shift(i: number): string {
  const span = new Span(i, 2);
  churn(30000);
  const first = span.shifted(shifts[i % 3]);
  churn(30000);
  const next = new Span(i, 7);
  return first + "|" + next.shifted(shifts[(i + 1) % 3]);
}
console.log(shift(0), shift(1), shift(2));

const captured = "captured-literal";
const readers: Array<() => string> = [];
for (let r = 0; r < 20; r++) {
  const out = run(r);
  readers.push(() => captured + "#" + r);
  if (r % 5 === 0 || r === 19) console.log(out);
}
churn(20000);
console.log(readers.map((f) => f()).slice(0, 3).join(" "));
