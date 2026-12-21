// R-GUARD-BACKEDGE with an assignment in a for-in body: a guard in a loop of the
// outer function narrows `node`, and a for-in body inside the same loop assigns
// `node` a value the guard did not let through. The back edge must carry it.

type Node = { next: any; v: number };

function chain(n: number): Node {
  let head: Node = { next: undefined, v: 0 };
  for (let i = 1; i < n; i++) head = { next: head, v: i };
  return head;
}

function walk(tree: any, obj: any): number {
  let node: any = tree;
  let steps = 0;
  while (true) {
    if (typeof node === "number") return node * 1000 + steps;
    steps++;
    for (const k in obj) {
      if (k === "b" && steps > 2) node = obj[k];
    }
    if (typeof node !== "object") continue;
    node = node.next;
    if (node === undefined) return -steps;
  }
}

function walkStr(tree: any, obj: any): string {
  let node: any = tree;
  let out = "";
  for (let i = 0; i < 20; i++) {
    if (typeof node === "string") return out + "|" + node;
    if (node === null) return out + "|null";
    out += node.v;
    for (const k in obj) {
      if (obj[k] === i) node = k;
      else if (k === "z" && i === 7) node = null;
    }
    if (typeof node === "object" && node !== null) node = node.next ?? { next: undefined, v: 9 };
  }
  return out;
}

const t = chain(6);
console.log(walk(t, { a: 1, b: 7 }));
console.log(walk(t, { a: 1 }));
console.log(walk(chain(2), { b: 5 }));
console.log(walk(42, {}));
console.log(walkStr(chain(10), { x: 3 }));
console.log(walkStr(chain(10), { z: 99 }));
console.log(walkStr(chain(3), {}));
