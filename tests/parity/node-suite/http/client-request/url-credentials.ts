// Credentials in a request URL are sent as a Basic Authorization header.
import http from "node:http";
import { urlToHttpOptions } from "node:url";

const server = http.createServer((request, response) => {
  response.end(String(request.headers.authorization));
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const at = `127.0.0.1:${port}/`;

const sent = (...args: any[]) =>
  new Promise<string>((done) => {
    try {
      (http.get as any)(...args, (response: any) => {
        let text = "";
        response.on("data", (chunk: any) => (text += chunk));
        response.on("end", () => done(text));
      }).on("error", (error: any) => done(`error ${error.code}`));
    } catch (error: any) {
      done(`${error.name}: ${error.message}`);
    }
  });

for (const user of ["user:pass", "user", "user:", ":pass", "a%20b:p%40%C3%A9", "u%3Ax:p", "a%zz:p", ""])
  console.log(JSON.stringify(user), await sent(`http://${user}${user && "@"}${at}`));

const url = `http://user:pass@${at}`;
console.log("URL", await sent(new URL(url)));
console.log("urlToHttpOptions", await sent(urlToHttpOptions(new URL(url))));
const options: [string, any][] = [
  ["no options of its own", {}],
  ["auth", { auth: "x:y" }],
  ["empty auth", { auth: "" }],
  ["undefined auth", { auth: undefined }],
  ["null auth", { auth: null }],
  ["lower-case header", { headers: { authorization: "mine" } }],
  ["header", { headers: { Authorization: "mine", "X-Other": "1" } }],
  ["empty header", { headers: { Authorization: "" } }],
];
for (const [label, value] of options) console.log(label, await sent(url, value));
const malformed = `http://a%zz:p@${at}`;
console.log("malformed, auth", await sent(malformed, { auth: "x:y" }));
console.log("malformed, undefined auth", await sent(malformed, { auth: undefined }));
// An array is a header of its own, whatever it holds: only "" gives way.
for (const value of ["", [""], [], ["mine"]]) {
  const headers = { Authorization: value };
  console.log(JSON.stringify(value), await sent(url, { headers }), await sent({ host: "127.0.0.1", port, auth: "x:y", headers }));
}
console.log("alone, auth", await sent({ host: "127.0.0.1", port, auth: "é:1" }));
console.log("alone, empty auth", await sent({ host: "127.0.0.1", port, auth: "" }));

const request = http.request(url);
console.log(request.getHeader("authorization"), request.path, request.host);
request.on("error", () => server.close());
request.destroy();
