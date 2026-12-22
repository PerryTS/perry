// A typed-array read under the key `undefined` is the property "undefined": each array below gets one, as data, as an
// accessor, through its prototype, or is no plain typed array. Every array has its own read site; each installer runs
// after a read that already missed.

const snamed = new Uint8Array([1, 0, 7, 3]);
const tnamed = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fnamed(i: number): string {
  const x = (tnamed[snamed[i]] || 12) + snamed[0];
  const y = tnamed[snamed[i]];
  const k = snamed[i];
  const z = tnamed[k];
  const w = (tnamed[snamed[i]] + snamed[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function shownamed(label: string): void {
  console.log("named", label, fnamed(0), fnamed(1), fnamed(2), fnamed(4), fnamed(9), fnamed(-1));
}
function installnamed_0(): void {
  (tnamed as any).undefined = 7;
}
function installnamed_1(): void {
  (tnamed as any).undefined = "s";
}
function installnamed_2(): void {
  delete (tnamed as any).undefined;
}
const squoted = new Uint8Array([1, 0, 7, 3]);
const tquoted = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fquoted(i: number): string {
  const x = (tquoted[squoted[i]] || 12) + squoted[0];
  const y = tquoted[squoted[i]];
  const k = squoted[i];
  const z = tquoted[k];
  const w = (tquoted[squoted[i]] + squoted[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showquoted(label: string): void {
  console.log("quoted", label, fquoted(0), fquoted(1), fquoted(2), fquoted(4), fquoted(9), fquoted(-1));
}
function installquoted_0(): void {
  (tquoted as any)["undefined"] = 7;
}
const scomputed = new Uint8Array([1, 0, 7, 3]);
const tcomputed = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fcomputed(i: number): string {
  const x = (tcomputed[scomputed[i]] || 12) + scomputed[0];
  const y = tcomputed[scomputed[i]];
  const k = scomputed[i];
  const z = tcomputed[k];
  const w = (tcomputed[scomputed[i]] + scomputed[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showcomputed(label: string): void {
  console.log("computed", label, fcomputed(0), fcomputed(1), fcomputed(2), fcomputed(4), fcomputed(9), fcomputed(-1));
}
function installcomputed_0(): void {
  (tcomputed as any)[scomputed[9]] = 7;
}
const sgetter = new Uint8Array([1, 0, 7, 3]);
const tgetter = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fgetter(i: number): string {
  const x = (tgetter[sgetter[i]] || 12) + sgetter[0];
  const y = tgetter[sgetter[i]];
  const k = sgetter[i];
  const z = tgetter[k];
  const w = (tgetter[sgetter[i]] + sgetter[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showgetter(label: string): void {
  console.log("getter", label, fgetter(0), fgetter(1), fgetter(2), fgetter(4), fgetter(9), fgetter(-1));
}
function installgetter_0(): void {
  Object.defineProperty(tgetter, "undefined", { get() { console.log("getter runs"); return 5; }, configurable: true });
}
function installgetter_1(): void {
  Object.defineProperty(tgetter, "undefined", { value: 0 });
}
const sassign = new Uint8Array([1, 0, 7, 3]);
const tassign = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fassign(i: number): string {
  const x = (tassign[sassign[i]] || 12) + sassign[0];
  const y = tassign[sassign[i]];
  const k = sassign[i];
  const z = tassign[k];
  const w = (tassign[sassign[i]] + sassign[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showassign(label: string): void {
  console.log("assign", label, fassign(0), fassign(1), fassign(2), fassign(4), fassign(9), fassign(-1));
}
function installassign_0(): void {
  Object.assign(tassign, { undefined: 7 });
}
const sassignjson = new Uint8Array([1, 0, 7, 3]);
const tassignjson = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fassignjson(i: number): string {
  const x = (tassignjson[sassignjson[i]] || 12) + sassignjson[0];
  const y = tassignjson[sassignjson[i]];
  const k = sassignjson[i];
  const z = tassignjson[k];
  const w = (tassignjson[sassignjson[i]] + sassignjson[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showassignjson(label: string): void {
  console.log("assignjson", label, fassignjson(0), fassignjson(1), fassignjson(2), fassignjson(4), fassignjson(9), fassignjson(-1));
}
function installassignjson_0(): void {
  Object.assign(tassignjson, JSON.parse(process.argv.length > 99 ? "{}" : '{"undefined":7}'));
}
const srsetrecv = new Uint8Array([1, 0, 7, 3]);
const trsetrecv = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function frsetrecv(i: number): string {
  const x = (trsetrecv[srsetrecv[i]] || 12) + srsetrecv[0];
  const y = trsetrecv[srsetrecv[i]];
  const k = srsetrecv[i];
  const z = trsetrecv[k];
  const w = (trsetrecv[srsetrecv[i]] + srsetrecv[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showrsetrecv(label: string): void {
  console.log("rsetrecv", label, frsetrecv(0), frsetrecv(1), frsetrecv(2), frsetrecv(4), frsetrecv(9), frsetrecv(-1));
}
function installrsetrecv_0(): void {
  Reflect.set({}, "undefined", 7, trsetrecv);
}
const sproto = new Uint8Array([1, 0, 7, 3]);
const tproto = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fproto(i: number): string {
  const x = (tproto[sproto[i]] || 12) + sproto[0];
  const y = tproto[sproto[i]];
  const k = sproto[i];
  const z = tproto[k];
  const w = (tproto[sproto[i]] + sproto[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showproto(label: string): void {
  console.log("proto", label, fproto(0), fproto(1), fproto(2), fproto(4), fproto(9), fproto(-1));
}
function installproto_0(): void {
  Object.setPrototypeOf(tproto, { undefined: 7 });
}
const spxproto = new Uint8Array([1, 0, 7, 3]);
const tpxproto = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fpxproto(i: number): string {
  const x = (tpxproto[spxproto[i]] || 12) + spxproto[0];
  const y = tpxproto[spxproto[i]];
  const k = spxproto[i];
  const z = tpxproto[k];
  const w = (tpxproto[spxproto[i]] + spxproto[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showpxproto(label: string): void {
  console.log("pxproto", label, fpxproto(0), fpxproto(1), fpxproto(2), fpxproto(4), fpxproto(9), fpxproto(-1));
}
function installpxproto_0(): void {
  Object.setPrototypeOf(tpxproto, new Proxy({}, { get: (_o, k) => (k === "undefined" ? 9 : undefined) }));
}
const sdunder = new Uint8Array([1, 0, 7, 3]);
const tdunder = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fdunder(i: number): string {
  const x = (tdunder[sdunder[i]] || 12) + sdunder[0];
  const y = tdunder[sdunder[i]];
  const k = sdunder[i];
  const z = tdunder[k];
  const w = (tdunder[sdunder[i]] + sdunder[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showdunder(label: string): void {
  console.log("dunder", label, fdunder(0), fdunder(1), fdunder(2), fdunder(4), fdunder(9), fdunder(-1));
}
function installdunder_0(): void {
  (tdunder as any).__proto__ = { undefined: 7 };
}
const srset = new Uint8Array([1, 0, 7, 3]);
const trset = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function frset(i: number): string {
  const x = (trset[srset[i]] || 12) + srset[0];
  const y = trset[srset[i]];
  const k = srset[i];
  const z = trset[k];
  const w = (trset[srset[i]] + srset[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showrset(label: string): void {
  console.log("rset", label, frset(0), frset(1), frset(2), frset(4), frset(9), frset(-1));
}
function installrset_0(): void {
  Reflect.set(trset, "undefined", 7);
}
const srdef = new Uint8Array([1, 0, 7, 3]);
const trdef = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function frdef(i: number): string {
  const x = (trdef[srdef[i]] || 12) + srdef[0];
  const y = trdef[srdef[i]];
  const k = srdef[i];
  const z = trdef[k];
  const w = (trdef[srdef[i]] + srdef[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showrdef(label: string): void {
  console.log("rdef", label, frdef(0), frdef(1), frdef(2), frdef(4), frdef(9), frdef(-1));
}
function installrdef_0(): void {
  Reflect.defineProperty(trdef, "undefined", { get() { return 6; } });
}
const sproxy = new Uint8Array([1, 0, 7, 3]);
const tproxy: any = new Proxy(new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]), {});
function fproxy(i: number): string {
  const x = (tproxy[sproxy[i]] || 12) + sproxy[0];
  const y = tproxy[sproxy[i]];
  const k = sproxy[i];
  const z = tproxy[k];
  const w = (tproxy[sproxy[i]] + sproxy[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showproxy(label: string): void {
  console.log("proxy", label, fproxy(0), fproxy(1), fproxy(2), fproxy(4), fproxy(9), fproxy(-1));
}
function installproxy_0(): void {
  tproxy.undefined = 7;
}
const spxget = new Uint8Array([1, 0, 7, 3]);
const tpxget: any = new Proxy(new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]), { get: (o: any, k) => (k === "undefined" ? 8 : o[k]) });
function fpxget(i: number): string {
  const x = (tpxget[spxget[i]] || 12) + spxget[0];
  const y = tpxget[spxget[i]];
  const k = spxget[i];
  const z = tpxget[k];
  const w = (tpxget[spxget[i]] + spxget[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showpxget(label: string): void {
  console.log("pxget", label, fpxget(0), fpxget(1), fpxget(2), fpxget(4), fpxget(9), fpxget(-1));
}
const owner = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77, 1, 2]);
const sview = new Uint8Array([1, 0, 7, 3]);
const tview = owner.subarray(1, 9);
function fview(i: number): string {
  const x = (tview[sview[i]] || 12) + sview[0];
  const y = tview[sview[i]];
  const k = sview[i];
  const z = tview[k];
  const w = (tview[sview[i]] + sview[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showview(label: string): void {
  console.log("view", label, fview(0), fview(1), fview(2), fview(4), fview(9), fview(-1));
}
function installview_0(): void {
  (tview as any).undefined = 7;
}
const sofview = new Uint8Array([1, 0, 7, 3]);
const base2 = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77, 1, 2]);
const tofview = base2.subarray(1, 9);
function fofview(i: number): string {
  const x = (tofview[sofview[i]] || 12) + sofview[0];
  const y = tofview[sofview[i]];
  const k = sofview[i];
  const z = tofview[k];
  const w = (tofview[sofview[i]] + sofview[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showofview(label: string): void {
  console.log("ofview", label, fofview(0), fofview(1), fofview(2), fofview(4), fofview(9), fofview(-1));
}
function installofview_0(): void {
  (base2 as any).undefined = 7;
}
const splain = new Uint8Array([1, 0, 7, 3]);
const tplain = new Uint8Array([0, 5, 250, 3, 100, 0, 9, 77]);
function fplain(i: number): string {
  const x = (tplain[splain[i]] || 12) + splain[0];
  const y = tplain[splain[i]];
  const k = splain[i];
  const z = tplain[k];
  const w = (tplain[splain[i]] + splain[1]) | 0;
  return x + "|" + y + "|" + typeof y + "|" + (y === undefined) + "|" + z + "|" + w;
}
function showplain(label: string): void {
  console.log("plain", label, fplain(0), fplain(1), fplain(2), fplain(4), fplain(9), fplain(-1));
}
shownamed("before");
showquoted("before");
showcomputed("before");
showgetter("before");
showassign("before");
showassignjson("before");
showrsetrecv("before");
showproto("before");
showpxproto("before");
showdunder("before");
showrset("before");
showrdef("before");
showproxy("before");
showpxget("before");
showview("before");
showofview("before");
showplain("before");
installnamed_0();
shownamed("data");
installnamed_1();
shownamed("string");
installnamed_2();
shownamed("deleted");
installquoted_0();
showquoted("data");
installcomputed_0();
showcomputed("data");
installgetter_0();
showgetter("getter");
installgetter_1();
showgetter("data");
installassign_0();
showassign("data");
installassignjson_0();
showassignjson("data");
installrsetrecv_0();
showrsetrecv("data");
installproto_0();
showproto("data");
installpxproto_0();
showpxproto("proxy");
installdunder_0();
showdunder("data");
installrset_0();
showrset("data");
installrdef_0();
showrdef("getter");
installproxy_0();
showproxy("data");
installview_0();
showview("on the view");
installofview_0();
showofview("on the owner");
showplain("after");

// Keys of other kinds on an array that has properties of those names.
const tk: any = new Uint8Array([10, 11, 12, 13]);
tk.null = "n";
tk.true = "t";
tk.false = "f";
tk.undefined = "u";
const keys: any[] = [null, true, false, 1n, "1", "-0", "NaN", "Infinity", "1.5", "undefined", undefined, 2, -1, 1.5, NaN, -0, 4];
function keyed(k: any): string {
  const y = tk[k];
  return typeof k + ":" + String(k) + "=" + String(y) + "/" + typeof y;
}
for (const k of keys) console.log(keyed(k));
