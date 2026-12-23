import * as http from "node:http";
import * as https from "node:https";

class Sub extends https.Agent {
  label = "sub";
}
class Deeper extends Sub {
  constructor(options: any) {
    super({ ...options, maxCachedSessions: 2 });
  }
}
class Plain extends http.Agent {}

const agent: any = new Sub({ maxCachedSessions: 3, defaultPort: 8443 } as any);
console.log("state:", agent.maxCachedSessions, agent.defaultPort, agent.protocol, agent.label);
console.log("cache:", JSON.stringify(agent._sessionCache), agent._sessionCache === agent._sessionCache);
console.log("classes:", agent instanceof Sub, agent instanceof https.Agent, agent instanceof http.Agent);
for (const key of ["a", "b", "c", "d"]) agent._cacheSession(key, `session ${key}`);
console.log("limit:", JSON.stringify(agent._sessionCache));
console.log("get:", agent._getSession("a"), agent._getSession("d"));
agent._evictSession("c");
console.log("evicted:", JSON.stringify(agent._sessionCache));
agent.maxCachedSessions = 0;
agent.defaultPort = 9;
agent._cacheSession("e", "session e");
console.log("written:", agent.maxCachedSessions, agent.defaultPort, agent._getSession("e"));

const usual: any = new Sub();
console.log("defaults:", usual.maxCachedSessions, usual.defaultPort, usual.protocol);
const deeper: any = new Deeper({ keepAlive: true });
console.log("deeper:", deeper.maxCachedSessions, deeper.keepAlive);
const plain: any = new Plain({ defaultPort: 8080 } as any);
console.log("http:", plain.defaultPort, plain.protocol, plain.maxCachedSessions, plain._sessionCache);
