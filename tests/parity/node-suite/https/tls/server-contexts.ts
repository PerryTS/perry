import * as https from "node:https";
import { serverContexts } from "../../tls/fixtures/server-contexts.js";

await serverContexts((options: any, listener: any) => https.createServer(options, listener));
