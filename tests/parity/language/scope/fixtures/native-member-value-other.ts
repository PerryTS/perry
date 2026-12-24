import path from "node:path";
const P: any = process;
const B: any = Buffer;
export const originals = { from: B.from, cwd: P.cwd, join: path.join };
export const readAgain = () => [B.from !== originals.from, P.cwd !== originals.cwd, path.join !== originals.join];
