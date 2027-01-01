const map: any = new Map([["a", "map"]]);
{ const s = new FormData(); s.append("a", "form"); }
const s = map;
export { s };
{ const t = new FormData(); t.append("a", "form"); }
export const t: any = map;
{ const u = new FormData(); u.append("a", "form"); }
function u() {}
u.get = (key: string) => "function " + key;
export { u };
export const form = new FormData();
form.append("a", "form");
