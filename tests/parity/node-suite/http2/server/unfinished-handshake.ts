import * as http2 from "node:http2";
import { unfinishedHandshakes } from "../../tls/fixtures/unfinished-handshake.js";

await unfinishedHandshakes((options: any) => http2.createSecureServer(options, (_request, response) => response.end()));
