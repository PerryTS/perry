import http from "node:http";

// Bun.file reads its file when the body is sent. One that cannot be read fails
// the request with the read error; it does not send an empty body.
declare const Bun: any;
let requests = 0;
const server = http.createServer((request, response) => {
  request.on("error", () => {});
  request.resume();
  request.on("end", () => {
    requests++;
    response.end("ok");
  });
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const url = `http://127.0.0.1:${(server.address() as any).port}/`;
const missing = () => Bun.file("/nowhere/at/all");
const post = (body: any) => new Request(url, { method: "POST", body });
const attempt = async (label: string, act: () => Promise<any>) => {
  try {
    const result = await act();
    console.log(label, "ok", result?.status ?? result);
  } catch (e: any) {
    console.log(label, e.name, e.code ?? e.cause?.code);
  }
};
await attempt("fetch", () => fetch(url, { method: "POST", body: missing() }));
await attempt("fetch of a Request", () => fetch(post(missing())));
await attempt("fetch of a clone", () => fetch(post(missing()).clone()));
await attempt("Request.text", () => post(missing()).text());
await attempt("Response.text", () => new Response(missing()).text());
await attempt("Blob", async () => new Blob([missing()]).text());
await attempt("FormData", async () => {
  const form = new FormData();
  form.append("f", missing(), "n");
  return fetch(url, { method: "POST", body: form });
});
console.log("requests", requests);
server.close();
server.closeAllConnections();
