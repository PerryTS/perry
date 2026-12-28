import "./reader.ts";
// An inner scope uses the name too: the error still names the binding.
try { console.log(early()); } catch (e) { console.log("same name", String(e)); }
{ const Twice = class {}; new Twice(); }
export const Box = class { static count = 1; x = 5; };
const Twice = class { x = 6; };
export { Twice };
export function makeBox() { return new Box(); }
function early() { return new Twice().x; }
