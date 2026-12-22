// @ts-nocheck
export default function f() { return "f"; }
export const swap = () => { f = () => "f2"; };
