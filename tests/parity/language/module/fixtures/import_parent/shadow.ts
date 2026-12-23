// @ts-nocheck
// An own export shadows the same name of a star source (16.2.1.6.3).
export * from "./base.ts";
class IpOwn { who() { return "own"; } }
export { IpOwn as IpEv };
