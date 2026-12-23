// A binding annotated as a typed array that holds an array literal: the
// annotation is no proof, also when the literal's elements live in locals.
const t = (n: string, f: () => any) => { let r: string; try { const v = f(); r = typeof v + " " + String(v); } catch (e: any) { r = "throws " + e.name; } console.log(n + ": " + r); };
const one: any = JSON.parse("1");
const big: any = BigInt(1);
t("i32 xor", () => { const u: Int32Array = ["12"] as any; return one ^ u[0]; });
t("i32 xor bigint", () => { const u: Int32Array = [5n] as any; return big ^ u[0]; });
t("i32 minus", () => { const u: Int32Array = ["12"] as any; return one - u[0]; });
t("i32 plus", () => { const u: Int32Array = ["12"] as any; return one + u[0]; });
t("i32 less", () => { const u: Int32Array = ["12"] as any; return one < u[0]; });
t("i32 local", () => { const u: Int32Array = ["12"] as any; const b = u[0]; return one ^ b; });
t("i32 masked", () => { const u: Int32Array = ["12", "3"] as any; return u[one & 1] | 0; });
t("i32 miss", () => { const u: Int32Array = ["12"] as any; return u[4]; });
t("i32 numbers", () => { const u: Int32Array = [1.5, 2] as any; return u[0] + u[1] * 2; });
t("u8 xor", () => { const u: Uint8Array = ["12"] as any; return one ^ u[0]; });
t("u8 minus", () => { const u: Uint8Array = ["12"] as any; return one - u[0]; });
t("u8 plus", () => { const u: Uint8Array = [300] as any; return one + u[0]; });
t("u8 read", () => { const u: Uint8Array = ["12"] as any; return u[0]; });
t("u8 store", () => { const u: Uint8Array = [1] as any; u[0] = 300; return u[0]; });
t("i32 store", () => { const u: Int32Array = [1] as any; u[0] = 1.5; return u[0] * 2; });
t("i32 update", () => { const u: Int32Array = [1.5] as any; u[0]++; return u[0] | 0; });
t("i32 compound", () => { const u: Int32Array = ["5"] as any; u[0] ^= one; return u[0]; });
t("f64 minus", () => { const u: Float64Array = ["12"] as any; return one - u[0]; });
t("f64 plus", () => { const u: Float64Array = ["12"] as any; return one + u[0]; });
t("f64 math", () => { const u: Float64Array = ["9"] as any; return Math.sqrt(u[0]); });
t("f64 xor", () => { const u: Float64Array = ["12"] as any; return one ^ u[0]; });
t("i32 imul", () => { const u: Int32Array = ["12"] as any; return Math.imul(u[0], 3); });
t("i32 length", () => { const u: Int32Array = ["12"] as any; return u.length; });
t("i32 index", () => { const u: Int32Array = [1] as any; return [7, 8][u[0]]; });
function direct(u: Int32Array, n: number, z: any): any { return z ^ u[n]; }
t("inlined", () => direct(["12"] as any, 0, 1));
t("inlined bigint", () => direct([5n] as any, 0, 1n));
function sum(u: Float64Array, n: number): any { let s = 0; for (let i = 0; i < n; i++) s += u[i]; return s; }
t("inlined sum", () => sum([1, 2.5, 3] as any, 3));
const table = [[1, 2], [3, 4]];
t("row", () => { const u: Int32Array = table[one] as any; return (one ^ u[1]) + "," + (one - u[0]); });
t("object", () => { const u: Int32Array = { 0: "12", k: 1 } as any; return (one ^ u[0]) + "," + (one - u[0]); });
t("split", () => { const s: string = "12,13" + (one > 5 ? "x" : ""); const u: Int32Array = s.split(",") as any; return (one ^ u[0]) + "," + (one - u[1]) + "," + (one + u[1]); });
t("buffer", () => { const u: Buffer = ["12"] as any; return (one ^ u[0]) + "," + (one - u[0]); });
t("nullable", () => { const u: Int32Array | null = ["12"] as any; return (one ^ u![0]) + "," + (one - u![0]); });
class Pair { 0: any = "12"; 1: any = 5; }
t("instance", () => { const u: Int32Array = new Pair() as any; return (one ^ u[0]) + "," + (one - u[1]); });
t("rebound", () => { let u: Int32Array = ["12"] as any; const a = one ^ u[0]; u = new Int32Array([7]); return a + "," + (one ^ u[0]); });
