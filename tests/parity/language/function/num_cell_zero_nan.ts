// -0 and NaN in captured Number cells.
function negZero() {
  let z = -0;
  const read = () => Object.is(z, -0);
  const neg = () => { z = -z; return z; };
  const r: any[] = [read(), 1 / z];
  neg(); r.push(read(), 1 / z);
  neg(); r.push(read(), 1 / z);
  z++; z--; r.push(read(), 1 / z);
  let m = 0;
  const mm = () => { m = m * -1; return 1 / m; };
  r.push(mm(), mm());
  return r.join(" ");
}
console.log(negZero());

function nanCell() {
  let n = 0 / 0;
  const inc = () => n++;
  const r: any[] = [inc(), n, Number.isNaN(n)];
  n = Infinity; inc(); r.push(n);
  n = -Infinity; r.push(--n);
  n = 2 ** 53; n++; r.push(n);
  n = 0.1; n += 0.2; r.push(n);
  return r.join(" ");
}
console.log(nanCell());
