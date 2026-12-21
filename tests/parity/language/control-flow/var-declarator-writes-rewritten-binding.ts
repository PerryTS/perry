// A var declarator stores into the one binding of its name, so a later
// `var out = [..]` or `var r = {..}` writes the binding a rewrite replaced:
// the array producer's accumulator and the merged return record.

// d07_deforest_consumer
function build(n: number): number[] { var out: number[] = []; for (let i = 0; i < n; i++) { out.push(i); if (i === 2) { var out: number[] = [100]; } } return out; }
function build2(n: number): number[] { var out: number[] = []; out.push(n); var out: number[] = [n * 2, n * 3]; return out; }
function run(): string { const outer: number[] = []; const child = build(5); for (let j = 0; j < child.length; j++) outer.push(child[j]); const c2 = build2(4); for (let j = 0; j < c2.length; j++) outer.push(c2[j]); return outer.join(","); }
console.log("d07_deforest_consumer", run());

// d08_return_record_entry
function pick(k: number): number { do { if (k > 0) { r = { x: 1, y: 2 }; break; } r = { x: 3, y: 4 }; break; } while (false); if (k > 5) { var r: any = { x: 10, y: 20 }; } return r.x + r.y; }
function pick2(k: number): number { do { if (k > 0) { r = { x: 1, y: 2 }; break; } r = { x: 3, y: 4 }; break; } while (false); for (var r of [{ x: 5, y: 5 }]) { if (k < 5) break; } return r.x + r.y; }
console.log("d08_return_record_entry", pick(1), pick(9), pick(0), pick2(1), pick2(9));
