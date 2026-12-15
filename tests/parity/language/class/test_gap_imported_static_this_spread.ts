import { Resp } from "./fixtures/imported_static_this_spread/lib.ts";
import * as L from "./fixtures/imported_static_this_spread/lib.ts";
import { Resp as StarResp } from "./fixtures/imported_static_this_spread/star.ts";
import { Renamed } from "./fixtures/imported_static_this_spread/renamed.ts";
function t(name: string, f: () => unknown) {
  try { const v = f() as Resp; console.log(`${name} ok ${v.status}`); } catch (e) { console.log(`${name}! ${(e as Error).message}`); }
}
const triple: [number, object, unknown] = [200, {}, []];
const loose: unknown[] = [201, {}, []];
t("plain", () => Resp.get(200, {}, []));
t("spreadTuple", () => Resp.get(...triple));
t("spreadLoose", () => (Resp.get as any)(...loose));
t("spreadAsAny", () => Resp.get(...(loose as [number, object, unknown])));
t("make", () => Resp.make(202));
class Local { status: number; constructor(status: number) { this.status = status; } static get(...a: number[]) { return new this(a[0]); } }
t("localSpread", () => Local.get(...[203]) as unknown as Resp);
t("namespaceSpread", () => L.Resp.get(...triple));
t("exportStarSpread", () => StarResp.get(...triple));
t("renamedSpread", () => Renamed.get(...triple));
