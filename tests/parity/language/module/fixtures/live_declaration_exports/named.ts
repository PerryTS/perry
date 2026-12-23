// @ts-nocheck
class Ev { who() { return "ev"; } }
class Ot { who() { return "ot"; } }
function fn() { return "fn"; }
export { Ev as Base, Ot, fn as func };
export const swap = () => { Ev = Ot; fn = () => "fn2"; };
