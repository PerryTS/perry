import { mk } from "./mk.mjs";
export const unusedA = 1;
export let f = () => "arrow";
export function swap() { f = mk() }
