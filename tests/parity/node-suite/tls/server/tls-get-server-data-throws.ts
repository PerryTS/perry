import tls from "node:tls";

// _getServerData calls getTicketKeys and toString of the program. What they
// throw reaches the caller's catch: each class is only constructed there, so
// its method runs only through that catch.
class TicketFailure {
  code: number;
  constructor(code: number) { this.code = code; }
  describe() { return "ticket failure " + this.code; }
}
class HexFailure {
  encoding: string;
  constructor(encoding: string) { this.encoding = encoding; }
  explain() { return "no " + this.encoding; }
}

const proto: any = tls.Server.prototype;
try {
  proto._getServerData.call({ getTicketKeys() { throw new TicketFailure(7); } });
} catch (e: any) {
  console.log(e.describe());
}
try {
  proto._getServerData.call({
    getTicketKeys() {
      return { toString(encoding: string) { throw new HexFailure(encoding); } };
    },
  });
} catch (e: any) {
  console.log(e.explain());
}
for (const keys of [undefined, null, Object.create(null)]) {
  let caught = "none";
  try {
    proto._getServerData.call({ getTicketKeys() { return keys; } });
  } catch (e: any) {
    caught = e.name;
  }
  console.log(caught);
}
let missing = "none";
try {
  proto._getServerData.call({ getTicketKeys: 5 });
} catch (e: any) {
  missing = e.name;
}
console.log(missing);
