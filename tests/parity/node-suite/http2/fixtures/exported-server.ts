import http2 from "node:http2";

export const s = http2.createServer();
await new Promise<void>((resolve) => s.listen(0, "127.0.0.1", () => resolve()));
