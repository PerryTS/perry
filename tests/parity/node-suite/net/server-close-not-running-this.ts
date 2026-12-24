"use strict";
import * as net from "node:net";
import * as http from "node:http";
import * as https from "node:https";

function stopped(name: string, server: any) {
  server.on("close", function (this: any) {
    console.log(name, "event", this === server);
  });
  const result = server.close(function (this: any, err: any) {
    "use strict";
    console.log(name, this === undefined, err.code, arguments.length);
  });
  console.log(name, "returns", result === server);
}
stopped("net", net.createServer());
stopped("http", http.createServer());
stopped("https", https.createServer());
