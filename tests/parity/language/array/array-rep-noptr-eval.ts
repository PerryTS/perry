// R-NOPTR-ELEM attack list: every path below stores a pointer into an Array
// whose other elements are booleans; each array must lose its noptr claim so
// the later boolean overwrite keeps testing the old element. The output is
// node's (eval and new Function see the whole file, so they live apart), also under PERRY_GC_FORCE_EVACUATE=1.
function churn(n: number) { let s = 0; for (let i = 0; i < n; i++) { const o = { x: i, y: [i], z: "s" + i }; s += o.y[0] + o.z.length; } return s; }
function show(tag: string, a: any[]) { console.log(tag, a.length, a.map((x) => x === null ? "null" : typeof x === "object" ? "obj" : String(x)).join(",")); }
{
const A: any[] = [true, true, true, true];
eval("A[1] = {}");
show("eval pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("eval", A);
}
{
const A: any[] = [true, true, true, true];
new Function("a", "a[1] = {}")(A);
show("new-Function pre", A);
churn(3000);
for (let i = 0; i < 4; i++) A[i] = i % 2 === 0;
churn(3000);
show("new-Function", A);
}
