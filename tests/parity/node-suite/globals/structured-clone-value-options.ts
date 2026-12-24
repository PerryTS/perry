// structuredClone called as a value (an alias, a member of globalThis, a cast
// callee) honours its options exactly as a direct call does.
function check(label: string, call: (v: unknown, o?: unknown) => unknown) {
  const buffer = new ArrayBuffer(16);
  new Uint8Array(buffer)[3] = 9;
  const moved = call(buffer, { transfer: [buffer] }) as ArrayBuffer;
  console.log(label, "transfer", buffer.byteLength, moved.byteLength, new Uint8Array(moved)[3]);

  const kept = new ArrayBuffer(8);
  const copy = call({ kept }, {}) as { kept: ArrayBuffer };
  console.log(label, "no transfer", kept.byteLength, copy.kept.byteLength, copy.kept !== kept);

  const plain = call({ a: [1, 2] }) as { a: number[] };
  console.log(label, "one argument", JSON.stringify(plain));

  for (const options of [1, { transfer: 5 }, { transfer: [{}] }]) {
    try {
      call(1, options);
      console.log(label, "no throw");
    } catch (e: any) {
      console.log(label, "throws", e.name);
    }
  }
  const detached = new ArrayBuffer(4);
  call(detached, { transfer: [detached] });
  try {
    call(detached, { transfer: [detached] });
    console.log(label, "no throw");
  } catch (e: any) {
    console.log(label, "detached", e.name);
  }
}

check("direct", (v, o) => structuredClone(v, o as StructuredSerializeOptions));
const alias = structuredClone;
check("alias", (v, o) => alias(v, o as StructuredSerializeOptions));
check("globalThis member", (v, o) => globalThis.structuredClone(v, o as StructuredSerializeOptions));
check("cast", (v, o) => (structuredClone as any)(v, o));
check("call", (v, o) => structuredClone.call(undefined, v, o as StructuredSerializeOptions));
