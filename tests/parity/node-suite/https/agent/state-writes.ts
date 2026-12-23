import * as https from "node:https";

const agent: any = new https.Agent();
console.log("one cache object:", agent._sessionCache === agent._sessionCache);
agent.maxCachedSessions = 1;
agent.protocol = "custom:";
agent.defaultPort = 9;
console.log("written:", agent.maxCachedSessions, agent.protocol, agent.defaultPort);
agent._cacheSession("a", "one");
agent._cacheSession("b", "two");
console.log("written limit:", JSON.stringify(agent._sessionCache));

const falsy: any = new https.Agent({ defaultPort: 0, protocol: "" } as any);
console.log("falsy options:", falsy.defaultPort, falsy.protocol);
const unlimited: any = new https.Agent({ maxCachedSessions: Infinity });
console.log("unlimited:", unlimited.maxCachedSessions);

const shared: any = https.globalAgent;
shared._cacheSession("key", "value");
console.log("global:", shared._getSession("key"), JSON.stringify(shared._sessionCache));
shared._evictSession("key");
console.log("global evicted:", JSON.stringify(shared._sessionCache));
