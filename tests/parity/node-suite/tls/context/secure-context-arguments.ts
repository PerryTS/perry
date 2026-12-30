// The constructor takes (secureProtocol, secureOptions, minVersion, maxVersion), not options.
import * as net from "node:net";
import tls from "node:tls";

const SecureContext: any = tls.SecureContext;
const show = (name: string, make: () => any) => {
  try {
    console.log(name, make());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const made = (...args: any[]) => () => typeof new SecureContext(...args).context;

console.log(tls.SecureContext.length, tls.connect.length, net.connect.length, net.createConnection.length);

show("method", made("TLSv1_2_method"));
show("versions", made(undefined, 4, "TLSv1.2", "TLSv1.3"));
show("nulls", made(null, null, null, null));
show("an object is no options", made({ minVersion: "x", ca: 5 }));
show("without new", () => SecureContext("TLS_method") instanceof SecureContext);
class Heir extends SecureContext {
  constructor() {
    super("TLSv1_2_method");
  }
}
show("subclass", () => {
  const heir: any = new Heir();
  return [heir instanceof Heir, heir instanceof SecureContext, typeof heir.context].join();
});

show("unknown method", made("TLSv9"));
show("empty method", made(""));
show("disabled method", made("SSLv3_method"));
show("minimum", made(undefined, 0, "x"));
show("maximum", made(undefined, 0, undefined, 5));
show("conflict", made("TLS_method", 0, "TLSv1.2"));
show("conflict of the maximum", made("TLS_method", 0, undefined, "TLSv1.2"));
show("conflict of a number", made(5, 0, "TLSv1.2"));
show("text as options", made(undefined, "x"));
show("fraction as options", made(undefined, 1.5));

for (const options of [
  { secureProtocol: "" },
  { minVersion: 5 },
  { minVersion: "" },
  { secureProtocol: 5, minVersion: "TLSv1.2" },
  { secureProtocol: "TLS_method", maxVersion: 5 },
]) {
  show("createSecureContext", () => typeof tls.createSecureContext(options as any).context);
}
