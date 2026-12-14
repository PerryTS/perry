import back from "./req_back.cjs";
export let early = "nothing";
try { early = "value " + back.load({}); } catch (e) { early = "threw " + (e instanceof Error); }
export const REQ_KEY = "req key";
