import { chans, type ColorType } from "./a.ts";
export interface Ihdr { bitDepth: number; colorType: ColorType }
export function bpp(ihdr: Ihdr): number { return ihdr.bitDepth * chans(ihdr.colorType); }
