// An array gets its own iterator after it was spread once: the first spread
// reads the elements, the later ones what the new iterator yields.
const change: any[] = [
  (a: any) => { a[Symbol.iterator] = function* () { yield { v: "late" }; }; },
];
const list: any[] = [{ v: "first" }];
const run = () => [...list].map((x) => x.v).join() + "/" + Array.from(list, (x) => x.v).join();
console.log(run());
for (const f of [...change]) f(list);
console.log(run());
for (const x of list) console.log(x.v);
const [q] = list;
console.log(q.v);
