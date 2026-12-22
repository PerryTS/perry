// R-SCOPE-PARAM: a parameter's property reads and field initializers next to
// parameters that the constructor's closures capture and write.
function churn(n: number) { let k: unknown[] = []; for (let i = 0; i < n; i++) k = [k.length, { i }, "s" + i]; return k.length; }
class Node {
  seen: string[] = [];
  bump: () => number;
  swap: (o: { id: number }) => { id: number };
  twice = this.seen.length * 2;
  owner: { id: number };
  label: string;
  constructor(owner: { id: number }, extra: { id: number }, label: string = "L" + owner.id) {
    let hits = 0;
    this.owner = owner;
    this.label = label;
    this.bump = () => { hits++; extra = { id: extra.id + 1 }; this.seen.push(label + ":" + extra.id); return hits; };
    this.swap = (o) => { const old = extra; extra = o; owner = old; hits += 10; this.owner = owner; return owner; };
    churn(2000);
  }
}
const n = new Node({ id: 1 }, { id: 100 });
churn(4000);
console.log(n.owner.id, n.label, n.twice, n.bump(), n.bump(), n.seen.join(","));
const back = n.swap({ id: 500 });
churn(4000);
console.log(back.id, n.owner.id, n.bump(), n.seen.join(","));
const m = new Node({ id: 2 }, { id: 200 }, "M");
console.log(m.owner.id, m.label, m.bump(), m.seen.join(","), n.bump(), n.seen.length);
