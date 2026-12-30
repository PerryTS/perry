// sizes: 500 4000
// operation: one request of http.get, keep-alive
// peer: serve
import http from "node:http";
const N = Number(process.argv[2] ?? 1);
const agent = new http.Agent({ keepAlive: true });
let sum = 0;
const get = (path: string) => new Promise<string>((resolve, reject) => {
  http.get({ host: "127.0.0.1", port: Number(process.argv[3]), path, agent }, (res) => {
    let text = "";
    res.setEncoding("utf8"); res.on("data", (c: string) => { text += c; }); res.on("end", () => resolve(text));
  }).on("error", reject);
});
for (let i = 0; i < N; i++) sum += (await get("/item/" + i)).length;
console.log(sum);
process.exit(0);
