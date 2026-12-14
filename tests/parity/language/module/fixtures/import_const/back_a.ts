import { readBack } from "./back_b.ts";
export const BACK = "back";
export const again = async () => (await import("./back_b.ts")).readBack() + readBack();
