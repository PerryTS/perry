// What the init gave a Response is still intact after the JS that its data or
// body runs, however much that JS allocates.
const allocate = () => {
  const rows: any[] = [];
  for (let k = 0; k < 100_000; k++) rows.push({ k: "v" + k });
  return JSON.stringify(rows).length;
};
const text = (i: number) => "status text number " + i;
const headers = (i: number) => new Headers({ n: "header " + i });
const data = { toJSON: allocate };
const iterable: any = {
  [Symbol.asyncIterator]() {
    allocate();
    return { next: async () => ({ done: true, value: undefined }) };
  },
};
const json = Response.json;

const calls: [string, (i: number) => Response][] = [
  ["json, literal init", (i) => Response.json(data, { statusText: text(i), headers: headers(i) })],
  ["json, literal headers", (i) => Response.json(data, { statusText: text(i), headers: { n: "header " + i } })],
  ["json, converted text", (i) => {
    const init: any = { statusText: { toString: () => text(i) }, headers: headers(i) };
    return Response.json(data, init);
  }],
  ["json as a value", (i) => {
    const init: any = { statusText: { toString: () => text(i) }, headers: headers(i) };
    return Reflect.apply(json, Response, [data, init]);
  }],
  ["async iterable body", (i) => new Response(iterable, { statusText: text(i), headers: headers(i) })],
];

for (const [name, call] of calls) {
  let wrong = 0;
  for (let i = 0; i < 20; i++) {
    try {
      const response = call(i);
      if (response.statusText !== text(i) || response.headers.get("n") !== "header " + i) wrong++;
    } catch {
      wrong++;
    }
  }
  console.log(name, "wrong:", wrong);
}
