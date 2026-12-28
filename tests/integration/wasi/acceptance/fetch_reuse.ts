// fetch() uses a connection again only after the loop has polled since its last
// response. The request held until then must be sent, and must move to another
// connection when the poll finds that the server ended this one.
const base = `http://127.0.0.1:${process.argv[process.argv.length - 1]}`;
const seen = new Set<string>();
let requests = 0;

async function get(path: string) {
  const [, connection] = (await (await fetch(base + path)).text()).split(" ");
  seen.add(connection);
  requests++;
  return connection;
}

async function main() {
  await get("/");
  await get("/");
  await new Promise((resolve) => setImmediate(resolve));
  await get("/");
  await new Promise((resolve) => setTimeout(resolve, 20));
  await get("/");
  console.log("answered", requests);

  const ended = await get("/end");
  // The server's FIN arrives while the loop cannot read it.
  for (const until = Date.now() + 50; Date.now() < until; );
  console.log("on another connection", (await get("/")) !== ended);

  for (let i = 0; i < 50; i++) await get("/");
  console.log("answered", requests, "reused", seen.size < 10);
}
main();
