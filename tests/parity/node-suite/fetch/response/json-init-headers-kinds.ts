// Every HeadersInit works in the init of Response.json.
const show = (name: string, r: Response) =>
  console.log(name, r.status, JSON.stringify(r.statusText), JSON.stringify([...r.headers]));
const attempt = (name: string, run: () => Response) => {
  try {
    show(name, run());
  } catch (e: any) {
    console.log(name, "throws", e.name, e.message);
  }
};
const headers: any[] = [
  [["x-a", "1"], ["x-b", "2"], ["x-a", "3"]],
  { "x-a": "1", "Content-Type": "text/x" },
  new Headers({ "x-a": "1" }),
  new Map([["x-a", "1"]]),
  undefined,
];
for (const h of headers) {
  const init: any = { status: 201, statusText: "Made", headers: h };
  attempt("init", () => Response.json({ a: 1 }, init));
  attempt("literal", () => Response.json({ a: 1 }, { headers: h }));
  const json: any = Response.json;
  attempt("value", () => json.call(Response, { a: 1 }, init));
}
for (const init of [{ headers: null }, { status: 204 }] as any[]) {
  try {
    Response.json(1, init);
  } catch (e: any) {
    console.log(e.name);
  }
}
