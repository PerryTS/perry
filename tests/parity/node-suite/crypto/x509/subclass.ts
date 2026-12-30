// X509Certificate and KeyObject can be extended, though neither can be called.
import * as crypto from "node:crypto";
import { KeyObject, X509Certificate, createSecretKey } from "node:crypto";
import { readFileSync } from "node:fs";

const pem = readFileSync(new URL("../../tls/fixtures/localhost-cert.pem", import.meta.url), "utf8");
const show = (name: string, make: () => any) => {
  try {
    console.log(name, make());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};

class Implicit extends X509Certificate {
  extra = 1;
  greeting() {
    return `hi ${this.subject}`;
  }
}
class Explicit extends crypto.X509Certificate {
  #seen: string;
  constructor(text: string, seen: string) {
    super(text);
    this.#seen = seen;
  }
  get seen() {
    return this.#seen;
  }
}
class Heir extends Implicit {
  constructor(...args: [string]) {
    super(...args);
  }
}

show("implicit", () => {
  const cert = new Implicit(pem);
  return [cert instanceof Implicit, cert instanceof X509Certificate, cert.extra, cert.greeting(), cert.constructor === Implicit,
    cert.serialNumber === new X509Certificate(pem).serialNumber, cert.checkHost("localhost"), cert.toString() === pem].join();
});
show("explicit", () => {
  const cert = new Explicit(pem, "yes");
  return [cert instanceof Explicit, cert instanceof X509Certificate, cert.seen, cert.subject].join();
});
show("heir", () => {
  const cert = new Heir(pem);
  return [cert instanceof Heir, cert instanceof Implicit, cert.extra, cert.greeting()].join();
});
show("no certificate", () => new (Implicit as any)());
show("bad certificate", () => new Implicit("abc"));

class Key extends (KeyObject as any) {}
show("key without a type", () => new (Key as any)());
show("key without a handle", () => new (Key as any)("secret", {}));
show("key of a key", () => new (Key as any)("secret", createSecretKey(Buffer.from("a"))));
