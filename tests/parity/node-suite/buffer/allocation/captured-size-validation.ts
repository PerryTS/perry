// A Buffer function called through a variable checks its arguments like the direct call (#17719).
const sizes: any[] = ["4", NaN, -1, Infinity, 2 ** 53, null, undefined, {}, true, 3n, [5], 0, 2.5, 7];
const show = (name: string, value: any, call: () => any) => {
  let line: string;
  try {
    const buf = call();
    line = `${Buffer.isBuffer(buf)} ${buf.length}`;
  } catch (e: any) {
    line = `${e.name} ${e.code} ${e.message}`;
  }
  console.log(name, typeof value, String(value), line);
};

const allocUnsafe: any = Buffer.allocUnsafe;
const key = "alloc" + "Unsafe";
for (const v of sizes) {
  show("captured", v, () => allocUnsafe(v));
  show("computed", v, () => (Buffer as any)[key](v));
  show("apply", v, () => Reflect.apply(allocUnsafe, Buffer, [v]));
}
show("no argument", undefined, () => allocUnsafe());

// The constructor as a value takes a size too.
const Ctor: any = Buffer;
for (const v of [NaN, -1, Infinity, 2 ** 53, 0, 2.5, 7]) {
  show("Ctor()", v, () => Ctor(v));
  show("new Ctor()", v, () => new Ctor(v));
}

const concat: any = Buffer.concat;
for (const v of ["ab", 1, undefined, {}, new Uint8Array(2)]) show("concat", v, () => concat(v));
show("concat length", 2, () => concat({}, 2));
show("concat list", 3, () => concat([Buffer.from("ab"), Buffer.from("c")]));
