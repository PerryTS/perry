import * as http from "node:http";
import * as https from "node:https";
import * as tls from "node:tls";
import * as net from "node:net";
import { EventEmitter } from "node:events";

console.log("asyncDispose", typeof https.Server.prototype[Symbol.asyncDispose],
            https.Server.prototype[Symbol.asyncDispose] === http.Server.prototype[Symbol.asyncDispose]);

class Derived extends https.Server {
  label = "class";
}
function Legacy(this: any) {
  https.Server.call(this);
  this.label = "function";
}
Object.setPrototypeOf(Legacy.prototype, https.Server.prototype);
Object.setPrototypeOf(Legacy, https.Server);

function exercise(server: any, next: () => void) {
  const events: string[] = [];
  const original = server.emit;
  server.emit = function (this: any, name: string, ...args: any[]) {
    events.push(name + ":" + (this === server));
    return original.call(this, name, ...args);
  };
  console.log(server.label, server instanceof https.Server, server instanceof tls.Server,
              server instanceof net.Server, server instanceof EventEmitter);
  console.log("timeout", server.setTimeout(500) === server, server.timeout);
  const started = server.listen(0, "127.0.0.1", function (this: any) {
    console.log("up", this === server, server.listening, server.address().port > 0);
    const ret = server.close(function (this: any, err: any) {
      console.log("down", this === server, err === undefined, server.listening);
      server.close(function (this: any, again: any) {
        console.log("again", this === undefined, again.code, events.join(","));
        next();
      });
    });
    console.log("close", ret === server);
  });
  console.log("listen", started === server);
}

exercise(https.createServer(), () => exercise(new https.Server(), () =>
  exercise(new Derived(), () => exercise(new (Legacy as any)(), () => {}))));
