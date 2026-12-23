import * as tls from "node:tls";
import { unfinishedHandshakes } from "../fixtures/unfinished-handshake.js";

await unfinishedHandshakes((options: any) => tls.createServer(options));
