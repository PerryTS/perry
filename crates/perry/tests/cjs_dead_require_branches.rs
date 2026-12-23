//! A `require` held only by a branch this build cannot take stays out of the
//! module graph; every other target stays in, and the output is Node's.

use std::path::{Path, PathBuf};
use std::process::Command;

const INDEX: &str = r#""use strict";
if (process.env.NODE_ENV === 'development') {
  if (process.env.FLAG) { module.exports = require('./dev-flag.js'); }
  else { module.exports = require('./dev.js'); }
} else {
  if (process.env.FLAG) { module.exports = require('./prod-flag.js'); }
  else { module.exports = require('./prod.js'); }
}
"#;
const ALL: [&str; 4] = ["dev-flag", "dev", "prod-flag", "prod"];
const UNSET_FLAG: [&str; 4] = [
    "--define",
    "process.env.NODE_ENV=\"production\"",
    "--define",
    "process.env.FLAG=undefined",
];

/// `main.js` requires the selector, from a package or from a user folder.
fn fixture(root: &Path, packaged: bool) {
    let folder = if packaged { "node_modules/dep" } else { "dep" };
    let dep = root.join(folder);
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::write(root.join("package.json"), r#"{"name":"app"}"#).unwrap();
    std::fs::write(dep.join("package.json"), r#"{"name":"dep"}"#).unwrap();
    std::fs::write(dep.join("index.js"), INDEX).unwrap();
    for name in ALL {
        let source = format!("exports.which = '{name}';\n");
        std::fs::write(dep.join(name).with_extension("js"), source).unwrap();
    }
    let specifier = if packaged { "dep" } else { "./dep" };
    let main = format!(
        "try {{ console.log(require('{specifier}').which); }} \
         catch (e) {{ console.log(e.code, e.message.split('\\n')[0].replace(/'.*[\\\\/]/, \"'\")); }}\n"
    );
    std::fs::write(root.join("main.js"), main).unwrap();
}

/// Compile `main.js`; the binary and which of [`ALL`] were collected.
fn compile(root: &Path, args: &[&str]) -> (PathBuf, Vec<&'static str>) {
    let compiler = PathBuf::from(env!("CARGO_BIN_EXE_perry"));
    let runtime = std::env::var_os("PERRY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| compiler.parent().unwrap().to_owned());
    let output = root.join("native");
    let result = Command::new(compiler)
        .current_dir(root)
        .args(["compile", "main.js", "--no-cache", "--no-auto-optimize"])
        .arg("--cache-dir")
        .arg(root.join("cache"))
        .args(args)
        .arg("-o")
        .arg(&output)
        .env("PERRY_RUNTIME_DIR", runtime)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let audit = std::fs::read_to_string(root.join("cache/audit.json")).unwrap();
    let collected = ALL
        .into_iter()
        .filter(|name| {
            ["/", "\\"]
                .iter()
                .any(|sep| audit.contains(&format!("{sep}{name}.js\"")))
        })
        .collect();
    (output, collected)
}

fn output(command: &mut Command, env: &[(&str, &str)]) -> String {
    let result = command
        .env_remove("NODE_ENV")
        .env_remove("FLAG")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

fn node(root: &Path, env: &[(&str, &str)]) -> String {
    output(Command::new("node").current_dir(root).arg("main.js"), env)
}

#[test]
fn defines_leave_one_target() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), true);
    let (binary, collected) = compile(dir.path(), &UNSET_FLAG);
    assert_eq!(collected, ["prod"]);
    let env = [("NODE_ENV", "production")];
    let native = output(&mut Command::new(binary), &env);
    assert_eq!(native, "prod\n");
    assert_eq!(native, node(dir.path(), &env));
}

/// The first `exports.value` stands in the dead branch; importers still see the
/// one that runs.
#[test]
fn a_named_export_of_the_live_branch_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root, true);
    let index = "if (process.env.FLAG) {\n  exports.value = require('./dev.js');\n} else {\n  exports.value = require('./prod.js');\n}\n";
    std::fs::write(root.join("node_modules/dep/index.js"), index).unwrap();
    std::fs::write(
        root.join("main.js"),
        "import { value } from 'dep';\nconsole.log(value.which);\n",
    )
    .unwrap();
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"app","type":"module"}"#,
    )
    .unwrap();
    let (binary, collected) = compile(root, &UNSET_FLAG);
    assert_eq!(collected, ["prod"]);
    let native = output(&mut Command::new(binary), &[]);
    assert_eq!(native, "prod\n");
    assert_eq!(native, node(root, &[]));
}

/// Without a define every target stays, and the program picks one at run time,
/// also when it sets the variable itself.
#[test]
fn without_a_define_every_target_stays() {
    for packaged in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path(), packaged);
        let main = dir.path().join("main.js");
        let source = std::fs::read_to_string(&main).unwrap();
        std::fs::write(
            &main,
            format!("if (process.env.SET) process.env.NODE_ENV = process.env.SET;\n{source}"),
        )
        .unwrap();
        let (binary, collected) = compile(dir.path(), &[]);
        assert_eq!(collected, ALL);
        for env in [
            &[][..],
            &[("FLAG", "1")],
            &[("NODE_ENV", "production")],
            &[("NODE_ENV", "development"), ("FLAG", "1")],
            &[("NODE_ENV", "test")],
            &[("SET", "development")],
        ] {
            let native = output(&mut Command::new(&binary), env);
            assert_eq!(native, node(dir.path(), env), "{env:?}");
        }
    }
}

/// Another module can still change the platform the test reads: `process['platform']`
/// is a property read, `process.platform` is the target's name. A dropped call then
/// fails like Node's for a file that is not there: the same code and
/// first message line, caught by the same `catch`.
#[test]
fn a_reached_dropped_call_fails_like_a_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root, true);
    let index = r#""use strict";
const log = [];
const describe = (e) => [e instanceof Error, e.name, e.code, e.message.split('\n')[0]].join(' ');
try {
  if (process['platform'] === 'none') { log.push('before'); require('./gone.js'); log.push('no'); }
} catch (e) { log.push('catch ' + describe(e)); } finally { log.push('finally'); }
function load() {
  try { return process['platform'] === 'none' ? require('./gone.js') : 'skipped'; }
  catch (e) { return e.code === 'MODULE_NOT_FOUND' ? 'fallback' : 'other'; }
}
log.push(load(), load());
let nested;
try { process['platform'] === 'none' && [1].forEach(() => require('gone-package')); }
catch (e) { nested = describe(e); }
exports.which = log.concat(nested).join('|');
"#;
    std::fs::write(root.join("node_modules/dep/index.js"), index).unwrap();
    let main = root.join("main.js");
    let source = std::fs::read_to_string(&main).unwrap();
    std::fs::write(
        &main,
        format!("if (process.env.TEST_PLATFORM) Object.defineProperty(process, 'platform', {{ value: process.env.TEST_PLATFORM }});\n{source}"),
    )
    .unwrap();
    let (binary, _) = compile(root, &[]);
    for env in [&[][..], &[("TEST_PLATFORM", "none")]] {
        let native = output(&mut Command::new(&binary), env);
        assert_eq!(native, node(root, env), "{env:?}");
        assert_eq!(native.contains("catch true Error"), !env.is_empty());
    }
}
