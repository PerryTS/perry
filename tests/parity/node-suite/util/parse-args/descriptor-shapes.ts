import { parseArgs } from "node:util";

// Option descriptors of every shape: plain literals (read by one walk of the
// key list) and the shapes that keep the by-name path (getters, inherited
// keys, deleted keys, accessor-backed options objects).

function probe(label: string, run: () => unknown): void {
  try {
    console.log(label, JSON.stringify(run()));
  } catch (err: any) {
    console.log(label, "THROW", err?.name, err?.code || "no-code", err?.message);
  }
}

// (a) a getter on a descriptor
probe("getter type", () =>
  parseArgs({ args: ["--flag"], options: { flag: { get type() { return "boolean"; } } as any } }),
);
probe("getter default", () =>
  parseArgs({
    args: [],
    options: { name: { type: "string", get default() { return "from-getter"; } } as any },
  }),
);

// (b) keys inherited from a prototype: Node reads own keys only
probe("inherited type", () =>
  parseArgs({ args: ["--a", "v"], options: { a: Object.create({ type: "string" }) } }),
);
probe("inherited default", () =>
  parseArgs({
    args: [],
    options: { a: Object.assign(Object.create({ default: "d" }), { type: "string" }) },
  }),
);
probe("inherited short", () =>
  parseArgs({
    args: ["-x"],
    strict: false,
    options: { a: Object.assign(Object.create({ short: "x" }), { type: "boolean" }) },
  }),
);

// (c) own short: undefined
probe("short undefined", () =>
  parseArgs({ args: [], options: { a: { type: "boolean", short: undefined } as any } }),
);

// (d) multiple: 1
probe("multiple 1", () =>
  parseArgs({ args: [], options: { a: { type: "string", multiple: 1 } as any } }),
);

// (e) defaults on a multiple option
probe("multiple default", () =>
  parseArgs({
    args: ["--tag", "x"],
    options: {
      tag: { type: "string", multiple: true, default: ["d1", "d2"] },
      list: { type: "string", multiple: true, default: ["only"] },
      flags: { type: "boolean", multiple: true, default: [true, false] },
    },
  }),
);
probe("multiple default not array", () =>
  parseArgs({ args: [], options: { tag: { type: "string", multiple: true, default: "x" } as any } }),
);
probe("default undefined", () =>
  parseArgs({ args: [], options: { a: { type: "string", default: undefined } } }),
);

// (f) a descriptor with a deleted key (holes)
probe("deleted key", () => {
  const desc: any = { type: "string", short: "q", default: "dv" };
  delete desc.short;
  return parseArgs({ args: [], options: { a: desc } });
});
probe("deleted then re-added", () => {
  const desc: any = { short: "q", type: "boolean" };
  delete desc.short;
  desc.short = "r";
  return parseArgs({ args: ["-r"], options: { a: desc } });
});

// options objects that are not plain data
probe("options getter", () => {
  const options: any = {};
  Object.defineProperty(options, "v", {
    enumerable: true,
    get() { return { type: "boolean", short: "v" }; },
  });
  return parseArgs({ args: ["-v"], options });
});
probe("options non-enumerable", () => {
  const options: any = { a: { type: "boolean" } };
  Object.defineProperty(options, "hidden", { enumerable: false, value: { type: "boolean" } });
  return parseArgs({ args: ["--a"], options, strict: false });
});
probe("options deleted key", () => {
  const options: any = { a: { type: "boolean" }, b: { type: "string", default: "bd" } };
  delete options.a;
  return parseArgs({ args: [], options });
});

// shorts: a single-letter long option answers "-a"; the first option that
// declares a letter owns it
probe("letter long option", () =>
  parseArgs({ args: ["-a"], options: { a: { type: "boolean" } } }),
);
probe("duplicate short", () =>
  parseArgs({
    args: ["-d"],
    options: { first: { type: "boolean", short: "d" }, second: { type: "boolean", short: "d" } },
  }),
);

// integer-like option names: errors follow own-key order
probe("index names order", () =>
  parseArgs({ args: [], options: { b: { type: "number" }, "1": { type: "nope" } } as any }),
);

// (g) 23 options + tokens
probe("23 options tokens", () => {
  const options: any = {};
  for (let i = 0; i < 20; i++) {
    options["opt" + i] = i % 2 ? { type: "boolean" } : { type: "string", default: "d" + i };
  }
  options.version = { type: "boolean", short: "V" };
  options.multi = { type: "string", multiple: true, short: "m" };
  options.neg = { type: "boolean" };
  return parseArgs({
    args: ["-V", "--opt0", "x", "-m", "a", "--multi=b", "--no-neg", "pos", "--", "--opt1"],
    options,
    allowPositionals: true,
    allowNegative: true,
    tokens: true,
  });
});
