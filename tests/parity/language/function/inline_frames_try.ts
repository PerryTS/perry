// R-INLINE-FRAMES: try/catch/finally around inlined calls that throw, and a
// rethrow from an inlined catch.
function f3(): string {
  const log: string[] = [];
  function thrower(v: number): number {
    if (v === 2) throw { code: v };
    return v;
  }
  function rethrower(v: number): number {
    try {
      return thrower(v);
    } catch (e: any) {
      log.push("inner " + e.code);
      throw e;
    }
  }
  for (let i = 0; i < 4; i++) {
    try {
      log.push("ok " + rethrower(i));
    } catch (e: any) {
      log.push("outer " + e.code);
    } finally {
      log.push("fin " + i);
    }
  }
  return log.join(";");
}
console.log(f3());
