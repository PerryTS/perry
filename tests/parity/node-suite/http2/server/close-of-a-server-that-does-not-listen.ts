import * as http2 from "node:http2";

const server = http2.createServer();
server.on("close", () => console.log("close"));
const told = (name: string, then: () => void) => (e: any) => {
  console.log(name, e?.code, e?.message);
  then();
};
console.log(server.close(told("never", () => {
  const secure = http2.createSecureServer({});
  secure.close(told("secure", () => {
    const listening = http2.createServer();
    listening.listen(0, () => listening.close(told("listening", () => {
      listening.close(told("again", () => {}));
    })));
  }));
})));
server.close();
