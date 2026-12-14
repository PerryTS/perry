import defer * as back from "./defer_user.ts";
export let tried = "nothing";
try { tried = String((back as any).deferRead({})); } catch (e) { tried = (e as Error).name; }
export const DEFER_KEY = "defer key";
