//! The hooks of a `Bun.build` plugin stay the plugin's hooks while an earlier
//! hook, a getter of its options or its filter allocates, on the main thread and in a worker.

use std::process::Command;

const SOURCE: &str = r#"
import { build } from "bun";
import { Worker, isMainThread, parentPort } from "node:worker_threads";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const allocate = (rounds = 3) => {
  for (let round = 0; round < rounds; round++) {
    const rows: any[] = [];
    for (let i = 0; i < 20000; i++) rows.push({ i, s: "x" + i, f: () => i });
  }
};
async function job(name: string) {
  const dir = mkdtempSync(join(tmpdir(), "bun-plugin-"));
  let entry = "";
  for (let i = 0; i < 12; i++) {
    writeFileSync(join(dir, `m${i}.js`), `export const a${i} = ${i};`);
    entry += `import { a${i} } from "./m${i}.js"; console.log(a${i});\n`;
  }
  writeFileSync(join(dir, "entry.js"), entry);
  const text = name + "-".repeat(40);
  const seen = [0, 0, 0, 0, 0];
  const hook = (index: number) => () => {
    allocate();
    if (text === name + "-".repeat(40)) seen[index]++;
    return undefined;
  };
  const plugin = {
    name: "plugin",
    setup(build: any) {
      build.onLoad({ filter: /m\d+\.js$/ }, hook(0));
      build.onLoad({ filter: /m\d+\.js$/ }, hook(1));
      const options = {
        filter: /m\d+\.js$/,
        get namespace() {
          for (let i = 0; i < 10; i++) allocate();
          return "file";
        },
      };
      build.onLoad(options, hook(2));
    },
  };
  // The test of such a filter runs this function. Each hook with one is the
  // only hook of its build: nothing has collected since it was registered.
  const slow = () => {
    const filter: any = /m\d+\.js$/;
    filter.exec = (path: string) => {
      if (!/m\d+\.js$/.test(path)) return null;
      allocate(6);
      return ["m"];
    };
    return filter;
  };
  const resolved = new Set<string>();
  const plugins = [
    plugin,
    { name: "load", setup: (build: any) => build.onLoad({ filter: slow() }, hook(3)) },
    {
      name: "resolve",
      setup: (build: any) =>
        build.onResolve({ filter: slow() }, (args: any) => {
          allocate();
          resolved.add(args.path);
          seen[4] = resolved.size;
          return undefined;
        }),
    },
  ];
  let success = true;
  for (const plugin of [...plugins, ...plugins.slice(1), ...plugins.slice(1)]) {
    const result: any = await build({ entrypoints: [join(dir, "entry.js")], plugins: [plugin] });
    success &&= result.success;
  }
  rmSync(dir, { recursive: true });
  return `${name} ${success} ${seen}`;
}

if (isMainThread) {
  console.log(await job("main"));
  const worker = new Worker(new URL(import.meta.url));
  worker.on("message", (message: string) => console.log(message));
  worker.on("error", (error: Error) => console.log("error", error.message));
} else {
  parentPort!.postMessage(await job("worker"));
}
"#;

#[test]
fn every_hook_runs_after_an_earlier_one_allocated() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("main.ts");
    let binary = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&entry, SOURCE).unwrap();
    let compiled = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .args(["compile", "--no-cache"])
        .arg(&entry)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&compiled.stderr);
    assert!(compiled.status.success(), "compile failed: {stderr}");
    let run = Command::new(binary).output().unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(
        stdout, "main true 12,12,12,36,12\nworker true 12,12,12,36,12\n",
        "{stderr}"
    );
}
