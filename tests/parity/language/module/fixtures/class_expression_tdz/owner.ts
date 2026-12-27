import "./reader.ts";
export const Box = class { static count = 1; x = 5; };
export function makeBox() { return new Box(); }
