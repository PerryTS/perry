// An agent, a request and a response have their class as constructor.
import * as http from "node:http";
import * as https from "node:https";

const has = (object: any) =>
  ["constructor" in object, Reflect.has(object, "constructor"), "absent" in object].join();
const agent: any = new http.Agent({ maxSockets: 3 });
console.log(agent.constructor === http.Agent, agent.constructor.name);
const second = new agent.constructor({ maxSockets: 7 });
console.log(second instanceof http.Agent, second.maxSockets);
const secure: any = new https.Agent();
console.log(secure.constructor === https.Agent, secure.constructor === http.Agent);
console.log("agents have", has(agent), has(secure));

const server = http.createServer((_request, response) => response.end("ok"));
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as { port: number };
  const request: any = http.get({ port, host: "127.0.0.1" }, (response: any) => {
    console.log("response", response.constructor === http.IncomingMessage, has(response));
    response.resume();
    response.on("end", () => server.close());
  });
  console.log("request", request.constructor === http.ClientRequest, has(request));
});
