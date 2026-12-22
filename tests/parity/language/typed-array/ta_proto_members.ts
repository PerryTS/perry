// A method, getter or constructor stored on a kind's prototype is the one a
// value of the kind finds (10.1.8.1). Uint8Array and
// Uint8ClampedArray are left out: the runtime still runs their builtin methods.
{
  const P: any = Int8Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Int8Array" }; };
  const t: any = new Int8Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = Int16Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Int16Array" }; };
  const t: any = new Int16Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = Uint16Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Uint16Array" }; };
  const t: any = new Uint16Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = Int32Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Int32Array" }; };
  const t: any = new Int32Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = Uint32Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Uint32Array" }; };
  const t: any = new Uint32Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = Float16Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Float16Array" }; };
  const t: any = new Float16Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = Float32Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Float32Array" }; };
  const t: any = new Float32Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = Float64Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "Float64Array" }; };
  const t: any = new Float64Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1) === t);
}
{
  const P: any = BigInt64Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "BigInt64Array" }; };
  const t: any = new BigInt64Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1n) === t);
}
{
  const P: any = BigUint64Array.prototype;
  P.fill = function (o: any) { return o.x + this.length; };
  Object.defineProperty(P, "at", { configurable: true, get() { return (o: any) => o.y; } });
  P.constructor = class D { tag = { z: "BigUint64Array" }; };
  const t: any = new BigUint64Array(2);
  console.log(t.fill({ x: "f" }), t.at({ y: "g" }), new t.constructor().tag.z);
  delete P.fill;
  console.log(t.fill(1n) === t);
}
