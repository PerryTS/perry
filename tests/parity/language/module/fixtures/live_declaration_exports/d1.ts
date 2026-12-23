// @ts-nocheck
export default class Ev { who() { return "ev"; } }
export class Ot { who() { return "ot"; } }
export const swap = () => { Ev = Ot; };
