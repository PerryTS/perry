import * as http from "node:http";
import * as https from "node:https";

for (const name of Object.keys(http.Agent.prototype)) {
  const method = (http.Agent.prototype as any)[name];
  const own = Object.getOwnPropertyDescriptor(http.Agent.prototype, name)!;
  console.log(
    name,
    typeof method,
    method.length,
    method.name,
    own.enumerable,
    own.writable,
    own.configurable,
  );
}
const agent = new http.Agent({ keepAlive: true });
class Sub extends http.Agent {}
class SecureSub extends https.Agent {}
const sub = new Sub();
const secure = new SecureSub();
for (const name of Object.keys(http.Agent.prototype)) {
  const method = (http.Agent.prototype as any)[name];
  console.log(
    name,
    (agent as any)[name] === method,
    (sub as any)[name] === method,
    (secure as any)[name] === (https.Agent.prototype as any)[name],
  );
}
console.log((sub as any).getName({ host: "h", port: 1 }));
console.log((secure as any).getName({ host: "h", port: 1, servername: "s" }));
console.log(secure.maxCachedSessions, sub.keepAlive, agent.options?.noDelay);
