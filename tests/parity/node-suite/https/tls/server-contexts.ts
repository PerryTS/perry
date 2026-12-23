import * as https from "node:https";
import { serverContexts } from "../../tls/fixtures/server-contexts.js";

const reads = await serverContexts((options: any, listener: any) => https.createServer(options, listener));
console.log(JSON.stringify(reads));

// No context stands for one without options.
const server = https.createServer({});
for (const context of [undefined, null, false, 1, []]) {
  try {
    server.addContext("a.test", context as any);
    console.log("ok");
  } catch (error: any) {
    console.log(error.name, error.code);
  }
}
