// R-NOPTR-ELEM attack list: every path below stores a pointer into an Array
// whose other elements are booleans; each array must lose its noptr claim so
// the later boolean overwrite keeps testing the old element. The output is
// node's, also under PERRY_GC_FORCE_EVACUATE=1.
function churn(n: number) { let s = 0; for (let i = 0; i < n; i++) { const o = { x: i, y: [i], z: "s" + i }; s += o.y[0] + o.z.length; } return s; }
function show(tag: string, a: any[]) { console.log(tag, a.length, a.map((x) => x === null ? "null" : typeof x === "object" ? "obj" : String(x)).join(",")); }
{
const A: any[] = [true, true, true, true];
function f(x: any[]) { x[1] = {}; }
f(A);
show("param pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("param", A);
}
{
const A: any[] = [true, true, true, true];
const o = { a: A };
o.a[1] = {};
show("field pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("field", A);
}
{
const A: any[] = [true, true, true, true];
const g = () => { A[1] = { k: 1 }; };
g();
show("closure pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("closure", A);
}
{
const A: any[] = [true, true, true, true];
Array.prototype.push.call(A, {});
show("push.call pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("push.call", A);
}
{
const A: any[] = [true, true, true, true];
A["1"] = {};
show("strkey pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("strkey", A);
}
{
const A: any[] = [true, true, true, true];
for (const k in A) { if (k === "1") A[k as any] = {}; }
show("for-in pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("for-in", A);
}
{
const A: any[] = [true, true, true, true];
function h(a: any[]) { (arguments as any)[0][1] = {}; }
h(A);
show("arguments pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("arguments", A);
}
{
const A: any[] = [true, true, true, true];
const B = A; B.unshift({});
show("alias pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("alias", A);
}
// Control: nothing stores a pointer, so this one array keeps its claim.
{
const A: any[] = [true, true, true, true];
show("control pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("control", A);
}
