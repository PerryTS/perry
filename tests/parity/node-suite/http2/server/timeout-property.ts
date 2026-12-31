import http2 from "node:http2";

// Assigning `server.timeout` ends idle sessions as `setTimeout()` does, and a
// GOAWAY without data has no third argument.
const server: any = http2.createServer();
console.log(server.timeout);
server.timeout = 100;
console.log(server.timeout);
server.on("session", (session: any) => session.on("timeout", () => console.log("session timeout")));
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${server.address().port}`);
  const late = setTimeout(() => {
    console.log("still open");
    client.destroy();
  }, 5000);
  client.on("goaway", (code, last, data) => console.log("goaway", code, last, data));
  client.on("close", () => {
    clearTimeout(late);
    console.log("client close");
    server.close(() => console.log("server closed"));
  });
});
