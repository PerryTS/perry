// A net connect error's own properties (errno, code, syscall, address, port)
// serialize in every JSON.stringify mode, as Node's do.
import * as net from "net";

const socket = net.connect(1, "127.0.0.1");
socket.on("error", (e: any) => {
  console.log("keys", Object.keys(e).join(","));
  console.log("element", JSON.stringify([e]));
  console.log("list", JSON.stringify(e, ["code", "syscall", "port"]));
  console.log("indent", JSON.stringify(e, null, 1));
  console.log("replacer", JSON.stringify(e, (k, v) => (k === "errno" ? undefined : v)));
});
