function t(n: string, f: () => any) { let r: any; try { r = f(); } catch (e: any) { r = "throws " + e.name + ": " + e.message; } console.log(n, r); }
const g1: any = function* (a: any, f = () => a) { var a: any; yield a; a = 2; yield f(); yield a; };
const g2: any = function* (a: any, f = () => a) { var a: any = 5; yield f(); yield a; };
const g3: any = function* (a: any, f = () => (a = 9)) { var a: any; f(); yield a; };
const g4: any = function* (a: any, f = () => a) { a = 7; yield f(); };
const g5: any = function* (a: any, f = () => a) { for (var a: any = 0; a < 2; a++) yield f() + ":" + a; };
const g6: any = function* (a: any, f = () => a) { var c = () => a; var a: any = 3; yield f() + ":" + c(); };
const g7: any = function* (a: any, b = 1) { var a: any; yield a; };
const n1: any = function (a: any, f = () => a) { var a: any; const r = [a]; a = 2; r.push(f(), a); return r; };
const n2: any = (a: any, f = () => a) => { var a: any = 5; return [f(), a]; };
const n3: any = async function (a: any, f = () => a) { var a: any; const r = [a]; a = 2; await 0; r.push(f(), a); return r; };
async function* g8(a: any, f = () => a) { var a: any; yield a; a = 2; yield f(); yield a; }
function* g9(a: any, f = () => a) { var a: any; yield a; a = 2; yield f(); yield a; }
class K { *m(a: any, f = () => a) { var a: any; yield a; a = 2; yield f(); yield a; } }
t("g1", () => [...g1(1)].join()); t("g2", () => [...g2(1)].join()); t("g3", () => [...g3(1)].join()); t("g4", () => [...g4(1)].join());
t("g5", () => [...g5(8)].join()); t("g6", () => [...g6(8)].join()); t("g7", () => [...g7(8)].join()); t("g9", () => [...g9(1)].join()); t("K", () => [...new K().m(1)].join());
t("n1", () => n1(1).join()); t("n2", () => n2(1).join());
(async () => { console.log("n3", (await n3(1)).join()); const o: any[] = []; for await (const x of g8(1)) o.push(x); console.log("g8", o.join()); })();
const h1: any = function (a: any, f = () => a) { function a() {} return [typeof a, f()]; };
const h2: any = ({ a, b }: any, f = () => [a, b]) => { var a: any = "own"; b = "shared"; return [a, b, ...f()]; };
const h3: any = function (a: any, set = (v: any) => { a = v; }) { var a: any; set("param"); return [a, arguments.length]; };
const h4: any = function (a: any, f = () => a) { if (a) { var a: any = "in block"; } return [a, f(), (() => a)()]; };
const h5: any = function (a: any, b = a) { var a: any; a = 2; return [a, b]; };
const h6: any = function (a: any, f = () => a) { for (var a of [5, 6]); const g = () => a; return [g(), f()]; };
const h7: any = function (...r: any[]) { const f = (x = () => r) => { var r: any = 1; return [r, x()]; }; return f(); };
t("h1", () => h1(1).join()); t("h2", () => h2({ a: 1, b: 2 }).join()); t("h3", () => h3("start").join());
t("h4", () => h4(1).join()); t("h5", () => h5(1).join()); t("h6", () => h6(1).join()); t("h7", () => h7(3, 4).join());
