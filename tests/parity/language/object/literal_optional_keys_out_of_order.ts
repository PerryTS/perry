// A literal whose optional keys are added out of their declared order (a later
// key first) moves to a sibling key list with the same slots. Its proven reads
// and stores stay on their slots, and under PERRY_VERIFY_FACTS=1 the object is
// still the literal's proven class (three.js RenderTarget._setTextureOptions).

function textureOptions(options: any = {}) {
  const values: any = { minFilter: 1006, generateMipmaps: false, flipY: false, internalFormat: null };
  if (options.mapping !== undefined) values.mapping = options.mapping;
  if (options.wrapS !== undefined) values.wrapS = options.wrapS;
  if (options.magFilter !== undefined) values.magFilter = options.magFilter;
  if (options.minFilter !== undefined) values.minFilter = options.minFilter;
  if (options.type !== undefined) values.type = options.type;
  return values;
}

function late(o: any) {
  const v: any = { a: 1 };
  if (o.m !== undefined) v.m = o.m;
  if (o.n !== undefined) v.n = o.n;
  if (o.k !== undefined) v.m = o.k;
  if (o.j !== undefined) v.q = o.j;
  v.a = o.a ?? v.a;
  return v;
}

function show(v: any) {
  return v.a + "/" + v.m + "/" + v.n + "/" + v.q;
}

const opts = [{}, { type: 1009 }, { minFilter: 1003, magFilter: 1003 }, { wrapS: 1001, minFilter: 1008 }, { mapping: 300, magFilter: 1006 }];
for (const o of opts) {
  const v = textureOptions(o);
  console.log(v.minFilter, v.magFilter, v.wrapS, Object.keys(v).join(","));
}

const xs = [late({ m: 1, n: 2 }), late({ n: 3, k: 4 }), late({ n: 5, j: 6, a: 7 }), late({ n: 7, k: 8, j: 9 }), late({})];
for (const x of xs) console.log(show(x), Object.keys(x).join(","), JSON.stringify(x));
