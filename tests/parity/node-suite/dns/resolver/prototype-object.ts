// A constructible node:dns Resolver export owns an ordinary `prototype`
// object whose `constructor` is the export: a read of it is an object, and
// what runs on that object runs.
import dns from "node:dns";
import * as dnsPromises from "node:dns/promises";

function describe(label: string, C: any): void {
  const p = C.prototype;
  if (p === undefined) {
    console.log(label, "no prototype");
    return;
  }
  console.log(label, typeof p, p.constructor === C, p !== Object.prototype);
}

describe("callback", dns.Resolver);
describe("promise", dnsPromises.Resolver);
describe("alias", dns.promises.Resolver);
console.log("distinct", dns.Resolver.prototype !== dnsPromises.Resolver.prototype);
console.log("same", dns.promises.Resolver.prototype === dnsPromises.Resolver.prototype);
