// Each value of a response and a request is converted or refused by its type.
import http from "node:http";

const values: any[] = JSON.parse('[1e-310, 5e-324, 2.03, 42, true, null, {"a": 1}, ["a", "b"], "text"]');

function attempt(what: string, run: () => any): void {
  try {
    run();
    console.log(what, "ok");
  } catch (error: any) {
    console.log(what, error.name, error.code);
  }
}

const server = http.createServer((req, res) => {
  const any: any = res;
  for (const value of values) {
    const name = JSON.stringify(value);
    attempt("setHeader " + name, () => any.setHeader("x-value", value));
    console.log("  gives", JSON.stringify(any.getHeader("x-value")));
    any.removeHeader("x-value");
    attempt("on " + name, () => any.on("finish", value));
    if (typeof value !== "string") attempt("write " + name, () => any.write(value));
  }
  res.end("done");
});
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as any;
  const req: any = http.get({ port, host: "127.0.0.1", headers: { "x-id": values[0] } }, (res) => {
    res.resume();
    res.on("end", () => server.close(() => console.log("closed")));
  });
  for (const value of values) {
    if (typeof value !== "function") attempt("request on " + JSON.stringify(value), () => req.on("socket", value));
  }
});
