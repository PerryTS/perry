// 600 throws per shape through a finally of varying size: each arrives whole.
let sink = 0;
function churn(n: number): void { let keep: any[] = []; for (let i = 0; i < n; i++) { keep.push({ i, s: "s" + i, a: [i, i + 1] }); if (keep.length > 500) { sink += keep.length; keep = []; } } sink += keep.length; }
// an ordinary object thrown out of a catch with a finally that allocates
function L(n: number, s: number): string { let got: any = null;
  try { try { throw 1; } catch { throw { again: n + 1, s: "re" + n }; } finally { churn(s); } } catch (e2: any) { got = e2; } churn(50); return JSON.stringify(got); }
// the same out of a try with only a finally
function T(n: number, s: number): string { let got: any = null;
  try { try { throw { again: n + 1, s: "re" + n }; } finally { churn(s); } } catch (e2: any) { got = e2; } churn(50); return JSON.stringify(got); }
// no finally: the control
function C(n: number, s: number): string { let got: any = null;
  try { try { throw 1; } catch { churn(s); throw { again: n + 1, s: "re" + n }; } } catch (e2: any) { got = e2; } churn(50); return JSON.stringify(got); }
let l = 0, t = 0, c = 0, ex = "";
for (let i = 0; i < 600; i++) { const want = JSON.stringify({ again: i + 1, s: "re" + i }); const s = 200 + (i * 37) % 3000;
  const a = L(i, s); if (a !== want) { l++; ex = a; } if (T(i, s) !== want) t++; if (C(i, s) !== want) c++; }
console.log("wrong: catch+finally", l, "try+finally", t, "no finally", c, ex);
