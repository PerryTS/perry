export function load(which: string): Promise<any> { return import(`./open_${which}.ts`); }
export let early = "nothing";
load("user").then((m) => { early = m.openRead({}); });
export const OPEN_KEY = "open key";
