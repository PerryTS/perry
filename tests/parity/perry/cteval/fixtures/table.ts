// A pure table: a typed array, nested arrays, strings (no object literal:
// its runtime-minted shape keeps a module out of the image for now).
export const WIDTHS = new Uint8Array(8);
for (let i = 0; i < WIDTHS.length; i++) WIDTHS[i] = i * 3;
export const GRID: number[][] = [[1, 2], [3, 4], []];
export const NAMES = ["ALPHA", "BETA", "GAMMA"];
