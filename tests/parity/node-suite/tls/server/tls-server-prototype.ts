import tls from "node:tls";
import https from "node:https";

const proto = tls.Server.prototype as any;
const secure = https.Server.prototype as any;
console.log(Object.getOwnPropertyNames(proto).join(","));
console.log(Object.getOwnPropertyNames(secure).join(","));
console.log(Object.keys(proto).join(","));
console.log(Object.getPrototypeOf(secure) === proto);
for (const name of ["setSecureContext", "_getServerData", "_setServerData",
                    "getTicketKeys", "setTicketKeys", "addContext"]) {
  console.log(name, typeof proto[name], typeof secure[name], secure[name] === proto[name]);
}
