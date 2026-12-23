// @ts-nocheck
// Evaluated after cyc_b (its import): cyc_b reads `IpCy` in its dead zone.
import { early, late } from "./cyc_b.ts";
export class IpCy { who() { return "cy"; } }
export const report = () => [early, late()].join(" ");
