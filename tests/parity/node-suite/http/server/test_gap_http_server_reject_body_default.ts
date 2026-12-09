import { createServer } from "node:http";

function show(server: any) {
  console.log(Object.hasOwn(server, "rejectNonStandardBodyWrites"), server.rejectNonStandardBodyWrites);
}
show(createServer());
show(createServer({}));
show(createServer({ rejectNonStandardBodyWrites: undefined }));
show(createServer({ rejectNonStandardBodyWrites: true }));
show(createServer({ rejectNonStandardBodyWrites: false }));
