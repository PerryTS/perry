import * as https from "node:https";

function show(label: string, read: () => unknown) {
  try {
    console.log(label, read());
  } catch (error: any) {
    console.log(label, "throws", error.name, error.message);
  }
}

const symbol = Symbol("key");
const object = { toString: () => "object key" };
for (const key of [1, symbol, object] as any[]) {
  const agent: any = new https.Agent({ maxCachedSessions: 1 });
  agent._cacheSession(key, "session");
  show("cached:", () => agent._getSession(key));
  agent._evictSession(key);
  show("evicted:", () => agent._getSession(key));
  agent._cacheSession(key, "session");
  agent._cacheSession("next", "next");
  show("displaced:", () => [agent._getSession(key), agent._getSession("next")]);
}

for (const map of [null, undefined]) {
  const agent: any = new https.Agent();
  agent._sessionCache = { map, list: ["key"] };
  show("nullish map, get:", () => agent._getSession("key"));
  show("nullish map, cache:", () => agent._cacheSession("key", 1));
  show("nullish map, list:", () => agent._sessionCache.list);
  show("nullish map, evict:", () => agent._evictSession("key"));
}
for (const cache of [null, undefined]) {
  const agent: any = new https.Agent();
  agent._sessionCache = cache;
  show("nullish cache:", () => agent._sessionCache);
  show("nullish cache, get:", () => agent._getSession("key"));
  show("nullish cache, cache:", () => agent._cacheSession("key", 1));
  show("nullish cache, evict:", () => agent._evictSession("key"));
}
