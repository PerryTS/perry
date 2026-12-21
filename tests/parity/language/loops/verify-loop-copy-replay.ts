// A PERRY_VERIFY_FACTS=1 build adds checks to a loop (the counter's int32 check
// calls the verifier). A call-free loop copy must not be left at those checks:
// leaving it after the body wrote an outer variable ran the iteration twice.
// Each case below writes an outer variable once per iteration.

function maybe(i: number): number | null {
  return i % 3 === 0 ? null : i;
}
function never(i: number): number | null {
  return i === 20 ? null : i;
}
function maybeAny(i: number): any {
  return i % 3 === 0 ? null : i;
}

{
  let m = 0;
  for (let i = 0; i < 10; i++) {
    const x = maybe(i);
    if (x !== null) m += x;
    else m += 100;
  }
  console.log("maybe", m);
}
{
  let m = 0;
  for (let i = 0; i < 9; i++) {
    let x = maybe(i);
    if (x !== null) m += x;
    else m += 100;
  }
  console.log("y1 let", m);
}
{
  let m = 0.5;
  for (let i = 0; i < 9; i++) {
    const x = maybe(i);
    if (x !== null) m += x;
    else m += 100;
  }
  console.log("y2 fractional", m);
}
{
  let m = 0;
  for (let i = 0; i < 9; i++) {
    const x = maybe(i);
    if (x !== null) m += x * 1;
    else m += 100;
  }
  console.log("y3 times one", m);
}
{
  let m = 0;
  for (let i = 0; i < 9; i++) {
    const x = never(i);
    if (x !== null) m += x;
    else m += 100;
  }
  console.log("y4 never null", m);
}
{
  let m = 0;
  for (let i = 0; i < 9; i++) {
    const x = maybeAny(i);
    if (x !== null) m += x;
    else m += 100;
  }
  console.log("y5 any", m);
}
{
  let m = 0;
  let i = 0;
  while (i < 9) {
    const x = maybe(i);
    if (x !== null) m += x;
    else m += 100;
    i++;
  }
  console.log("while", m);
}
{
  let m = 0;
  for (let i = 0; i < 6; i++) {
    for (let j = 0; j < 5; j++) {
      const x = maybe(i + j);
      if (x !== null) m += x;
      else m += 100;
    }
  }
  console.log("nested", m);
}
{
  let m = 0;
  let log = "";
  for (let i = 0; i < 12; i++) {
    const x = maybe(i);
    if (x === null) continue;
    m += x;
    log += i;
  }
  console.log("continue", m, log);
}
{
  const out: number[] = [];
  let count = 0;
  for (let i = 0; i < 8; i++) {
    const x = maybe(i);
    count += x === null ? 1 : 2;
    out[i] = count;
  }
  console.log("array write", out.join(","), count);
}
