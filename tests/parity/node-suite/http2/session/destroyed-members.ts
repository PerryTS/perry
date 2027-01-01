import http2 from "node:http2";

// What a session tells and refuses before it is connected and after its end.
const server = http2.createServer();
const attempt = (name: string, call: () => unknown) => {
  try {
    console.log(name, call());
  } catch (error: any) {
    console.log(name, error.code, error.name);
  }
};
server.listen(0, "127.0.0.1", () => {
  const client: any = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  console.log("connecting", JSON.stringify(client.state), JSON.stringify(client.localSettings));
  client.on("connect", () => attempt("ping", () => client.ping((error: any) => {
    console.log("acknowledged", error, Object.keys(client.state).length > 0);
    client.close();
  })));
  client.on("close", () => {
    console.log("closed", JSON.stringify(client.state));
    attempt("ping", () => client.ping(() => {}));
    attempt("settings", () => client.settings({}));
    attempt("goaway", () => client.goaway());
    server.close();
  });
});
