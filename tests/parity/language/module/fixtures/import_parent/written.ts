// @ts-nocheck
// The exporter assigns its class declarations: importers read the binding.
export class IpW { who() { return "w"; } }
export class IpW2 { constructor() { this.o = 1; } who() { return "w2"; } }
IpW = IpW2;
export class IpWf { who() { return "wf"; } }
const swap = () => { IpWf = IpW2; };
swap();
export let IpLet = class { who() { return "let"; } };
IpLet = IpW2;
export class IpLate { who() { return "late"; } }
export const later = () => { IpLate = IpW2; };
