import * as https from "node:https";

const first = https.createServer();
first.listen(0, "127.0.0.1", () => {
  const other = new https.Server();
  const original = other.emit;
  other.emit = function (this: any, event: string, ...args: any[]) {
    console.log("emit", event, this === other);
    return original.call(this, event, ...args);
  };
  other.on("error", function (this: any, error: any) {
    console.log("error", error.code, this === other);
    first.close();
  });
  other.listen((first.address() as any).port, "127.0.0.1");
});
