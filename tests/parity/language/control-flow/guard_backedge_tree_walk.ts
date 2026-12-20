// R-GUARD-BACKEDGE: an `if (test of x) <leave>` in a loop narrows the value
// the back edge carries to the loop head; a guard that does not leave, and
// a `continue` out of the guard, carry the value before the test.

// Huffman-style tree of nested plain Arrays: leaves are Numbers.
function build(): any[] {
  const root: any[] = [];
  const a: any[] = [];
  const b: any[] = [];
  root[0] = a;
  root[1] = 7;
  a[0] = 1;
  a[1] = b;
  b[0] = 2;
  b[1] = 3;
  return root;
}

function walk(tree: any, bits: number[]): number {
  let i = 0;
  let node = tree;
  while (i < bits.length) {
    node = node[bits[i++]];
    if (typeof node === "number") return node;
    if (typeof node !== "object") throw new Error("invalid sequence");
  }
  return -1;
}

const t = build();
console.log(walk(t, [1]), walk(t, [0, 0]), walk(t, [0, 1, 0]), walk(t, [0, 1, 1]), walk(t, [0]));

// A malformed table: the tree itself is undefined (node's TypeError).
try {
  walk(undefined, [0]);
} catch (e: any) {
  console.log(e instanceof TypeError, e.message);
}
// A hole in the tree: the walk reads undefined and the guard throws.
const holey: any[] = [];
holey[1] = 5;
try {
  walk(holey, [0, 0]);
} catch (e: any) {
  console.log(e.message);
}
// A null element: typeof null is "object", so the next step reads null.
const withNull: any[] = [null, 4];
try {
  walk(withNull, [0, 0]);
} catch (e: any) {
  console.log(e instanceof TypeError, e.message);
}

// A guard that does not leave: the back edge carries every value.
function noExit(xs: any[]): string {
  let v: any = xs;
  let out = "";
  for (let k = 0; k < 4; k++) {
    if (typeof v !== "object") {
      out += "p" + String(v) + ",";
    }
    v = k % 2 === 0 ? 10 + k : [k];
    out += typeof v + ";";
  }
  return out;
}
console.log(noExit([1]));

// `continue` out of the guard: the loop head sees the value before it.
function cont(vals: any[]): string {
  let x: any = [0];
  let out = "";
  for (let k = 0; k < vals.length; k++) {
    out += typeof x === "object" ? "o" : typeof x === "number" ? "n" : "u";
    x = vals[k];
    if (x == null) continue;
    if (typeof x === "number") continue;
  }
  return out + (typeof x);
}
console.log(cont([[1], 2, undefined, null, [3], 4]));

// A nullish guard narrows the back edge too.
function chain(start: any): number {
  let p = start;
  let n = 0;
  while (true) {
    p = p.next;
    if (p === undefined) return n;
    n += p.v;
  }
}
console.log(chain({ next: { v: 1, next: { v: 2, next: undefined } } }));
try {
  chain({ next: { v: 1, next: null } });
} catch (e: any) {
  console.log(e instanceof TypeError, e.message);
}
