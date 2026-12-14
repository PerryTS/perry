import { BACK } from "./back_c.ts";
export const load = () => import("./back_a.ts");
export function readBack(): string { return BACK; }
