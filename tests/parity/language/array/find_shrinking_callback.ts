// find and its siblings read `length` once: indices that the callback removes
// are still visited, as `undefined`.
for (const how of ["pop", "shift", "splice", "length", "none"]) {
  const run = (method: "findIndex" | "findLastIndex") => {
    const a: any = [1, 2, 3];
    const seen: string[] = [];
    let calls = 0;
    const index = a[method]((v: any) => {
      seen.push(String(v));
      if (calls++ === 0) {
        if (how === "pop") a.pop();
        if (how === "shift") a.shift();
        if (how === "splice") a.splice(1, 2);
        if (how === "length") a.length = 1;
      }
      return v === undefined;
    });
    return `${index} [${seen}]`;
  };
  console.log(how, run("findIndex"), run("findLastIndex"));
}
const items: any = [1, 2, 3];
const popped = items.findIndex((v: any) => { items.pop(); return v === undefined; });
console.log(popped, items.length);
export {};
