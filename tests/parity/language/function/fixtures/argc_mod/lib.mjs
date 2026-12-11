export function count(a, b) { return arguments.length + ':' + a + ':' + b; }
export function flow(ab, bc, cd) { switch (arguments.length) { case 1: return ab; case 2: return function () { return bc(ab.apply(this, arguments)); }; case 3: return function () { return cd(bc(ab.apply(this, arguments))); }; } }
export const expr = function (a) { return arguments.length + '|' + a; };
function local(a) { return arguments.length; } export { local as renamed }; export default function dflt() { return arguments.length; }
export function who() { return (this === undefined ? 'u' : typeof this) + arguments.length; }
export function boom(a) { throw new Error('b' + arguments.length); }
