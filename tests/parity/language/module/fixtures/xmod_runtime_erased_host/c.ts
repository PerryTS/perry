import { type ColorType } from "./a.ts";
import { bpp, type Ihdr } from "./b.ts";
export function work(n: number): number { let s = 0; for (let i = 0; i < n; i++) { const h: Ihdr = { bitDepth: 8, colorType: i % 2 ? { kind: "rgb" } : { kind: "rgba" } }; s += bpp(h); } return s; }
