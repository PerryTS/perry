// @ts-nocheck
export class IpEv { who() { return "ev"; } }
export class IpCall { constructor() { this.init(); } init() {} }
export class IpSet { set flag(v) { this._f = v; } get flag() { return 7; } }
export class IpRO {}
Object.defineProperty(IpRO.prototype, "flag", { value: 5, writable: false });
export const seen = [];
export class IpRead { constructor() { seen.push("R" + String(this.flag)); } }
export class IpSink { constructor() { seen.push(this); } }
export class IpFrozen { constructor() { Object.preventExtensions(this); } }
class IpRenamed { who() { return "renamed"; } }
export { IpRenamed as Pub };
