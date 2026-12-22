// reads of a static field before its own definition inside the same class
const show = (tag: string, ...v: any[]): void => { console.log(tag, v.map((x) => typeof x + ":" + String(x)).join(" ")); };
class T1 { static a: any = T1.b; static b: any = 5; static c: any; static d = 1; }
show("top", T1.a, T1.b, Object.keys(T1));
{ class T2 { static a: any = T2.b; static b: any = 5; static c: any; static d = 1; } show("block", T2.a, T2.b, Object.keys(T2)); }
for (let i = 0; i < 2; i++) { class T3 { static a: any = T3.b; static b: any = 5 + i; } show("loop", T3.a, T3.b); }
function f(i: number) { class T4 { static a: any = T4.b; static b: any = 5 + i; static c: any; } const r = [T4.a, T4.b, T4.c]; T4.c = 1; return r; }
show("fn", ...f(0)); show("fn", ...f(1));
