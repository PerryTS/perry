// @ts-nocheck
class Ev { who() { return "ev"; } }
class Ot { who() { return "ot"; } }
export { Ev as default };
export const swap = () => { Ev = Ot; };
