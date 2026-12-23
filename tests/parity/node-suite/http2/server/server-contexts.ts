import * as http2 from "node:http2";
import "node:http";
import { serverContexts } from "../../tls/fixtures/server-contexts.js";

// allowHTTP1 is an own option also where the others are not.
const reads = await serverContexts((options: any, listener: any) =>
  http2.createSecureServer(Object.defineProperty(options, "allowHTTP1", { value: true, enumerable: true, configurable: true }), listener));
console.log(JSON.stringify(reads));
