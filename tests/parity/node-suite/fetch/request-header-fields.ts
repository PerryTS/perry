// What a server receives for every shape of `RequestInit.headers`: the names in
// their order, repeated names, case, coerced values, the getters that ran, and
// the rejection of an invalid init.
import * as http from "node:http";
import type { AddressInfo } from "node:net";

const server = http.createServer((req, res) => {
  const sent: string[] = [];
  for (let i = 0; i < req.rawHeaders.length; i += 2) {
    const key = req.rawHeaders[i].toLowerCase();
    if (key.startsWith("x-") || key === "cookie" || key === "set-cookie" || key === "accept") {
      sent.push(key + "=" + req.rawHeaders[i + 1]);
    }
  }
  res.end(JSON.stringify(sent));
});

async function show(label: string, url: string | Request, init?: any) {
  try {
    const response = await fetch(url as any, init);
    console.log(label + ": " + (await response.text()));
  } catch (error: any) {
    console.log(label + ": rejected " + error.name + " " + (error instanceof TypeError));
  }
}

server.listen(0, "127.0.0.1", async () => {
  const url = "http://127.0.0.1:" + (server.address() as AddressInfo).port + "/";
  await show("none", url);
  await show("empty", url, { headers: {} });
  await show("undefined", url, { headers: undefined });
  await show("literal", url, {
    headers: { "x-h": "8", "x-c": "3", "x-a": "1", "X-Upper": "U", "x-g": "7", "x-b": "2", "x-f": "6", "x-e": "5" },
  });

  const name = "x-computed";
  const base: Record<string, any> = { "x-z": "z", "x-y": "y" };
  await show("spread", url, { headers: { ...base, [name]: "c", "x-y": "y2" } });

  const own = new Headers({ "X-Two": "2", "x-one": "1" });
  own.append("x-two", "two");
  own.append("X-Three", "3");
  await show("Headers", url, { headers: own });
  await show("pairs", url, {
    headers: [["x-q", "1"], ["x-p", "2"], ["X-Q", "3"], ["x-o", "4"]],
  });
  await show("Map", url, { headers: new Map([["x-m2", "a"], ["x-m1", "b"]]) });
  await show("case folded", url, { headers: { "X-Same": "1", "x-same": "2" } });
  await show("set-cookie", url, { headers: [["set-cookie", "a=1"], ["x-k", "v"], ["set-cookie", "b=2"]] });

  await show("coerced", url, {
    headers: { "x-num": 1.5, "x-bool": true, "x-null": null, "x-undef": undefined, "x-arr": [1, 2], "x-obj": { toString: () => "str" } },
  });
  await show("trimmed", url, { headers: { "x-pad": "  in ner\t", "x-empty": "" } });
  await show("accept kept", url, { headers: { accept: "text/plain", "x-after": "1" } });

  const log: string[] = [];
  const recorded = {
    get "x-second"() { log.push("second"); return "s"; },
    get "x-first"() { log.push("first"); return "f"; },
    toJSON() { log.push("toJSON"); return {}; },
  };
  Object.defineProperty(recorded, "toJSON", { enumerable: false });
  await show("getters", url, { headers: recorded });
  console.log("getters ran: " + log.join());

  const init = {
    get method() { log.push("method"); return "POST"; },
    get headers() { log.push("headers"); return { "x-init": "i" }; },
    get body() { log.push("body"); return "payload"; },
  };
  log.length = 0;
  await show("init getters", url, init);
  console.log("headers read once: " + log.filter((entry) => entry === "headers").length);

  const request = new Request(url, { headers: { "x-r2": "r2", "x-r1": "r1" } });
  await show("request", request);
  await show("request and init", request, { headers: { "x-i2": "i2", "X-R1": "i1" } });
  await show("request, empty init", request, { headers: {} });

  await show("bad name", url, { headers: { "bad name": "v" } });
  await show("bad value", url, { headers: { "x-v": "a\nb" } });
  await show("empty name", url, { headers: { "": "v" } });
  await show("triple", url, { headers: [["x-a", "b", "c"]] });
  await show("null", url, { headers: null });
  await show("string", url, { headers: "x-a: b" });
  await show("throwing getter", url, { headers: { get "x-t"() { throw new RangeError("boom"); } } });
  server.close();
});
