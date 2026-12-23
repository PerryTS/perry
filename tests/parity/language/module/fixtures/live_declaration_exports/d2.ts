// @ts-nocheck
class Ev { who() { return "ev"; } }
class Ot { who() { return "ot"; } }
export default Ev;
export const swap = () => { Ev = Ot; };
export const cur = () => new Ev().who();
