//! A native glibc Linux executable needs no libm.so: perry's runtime defines
//! the C math names (perry-math's `c-abi`), so `**`, Math.atan2, Math.sin and
//! BigInt formatting (num-bigint's `log2`) resolve inside the binary, and the
//! link asks for `-lm` only as needed. The results are Node's.
#![cfg(all(target_os = "linux", target_env = "gnu"))]

use std::path::Path;
use std::process::Command;

const PROGRAM: &str = r#"
const a = parseFloat(process.env.PERRY_NO_SUCH_VAR ?? "1.5");
console.log(a ** 1.7, Math.pow(a, -2.25));
console.log(Math.atan2(a, 3), Math.sin(a * 1e6), Math.log2(a), Math.exp(a));
console.log(Math.hypot(a, 2, 3), Math.cbrt(a), Math.tanh(a));
console.log((12345678901234567890n * BigInt(Math.round(a * 1000))).toString());
"#;

/// Node 26 on x86-64 Linux.
const NODE_OUTPUT: &str = concat!(
    "1.9923018599150013 0.40160089049326436\n",
    "0.4636476090008061 0.5109987142462677 0.5849625007211562 4.4816890703380645\n",
    "3.905124837953327 1.1447142425533319 0.9051482536448664\n",
    "18518518351851851835000\n",
);

/// The C math names glibc's libm.so.6 exports that a perry program used to
/// import.
const LIBM_NAMES: &[&str] = &[
    "acos", "acosh", "asin", "asinh", "atan", "atan2", "atanh", "cos", "cosh", "exp", "expm1",
    "hypot", "log", "log10", "log1p", "log2", "pow", "sin", "sincos", "sinh", "tan", "tanh",
    "atan2f", "expf", "logf", "log2f", "powf", "sinf", "sincosf", "exp2", "acosf", "acoshf",
    "asinf", "asinhf", "atanf", "atanhf", "cosf", "coshf", "exp2f", "expm1f", "hypotf", "log10f",
    "log1pf", "sinhf", "tanf", "tanhf",
];

fn tool(binary: &Path, program: &str, args: &[&str]) -> String {
    let out = Command::new(program)
        .args(args)
        .arg(binary)
        .output()
        .unwrap_or_else(|e| panic!("run {program}: {e}"));
    assert!(out.status.success(), "{program} failed");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn native_executable_needs_no_libm() {
    let dir = std::env::temp_dir().join(format!("perry-no-libm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.ts"), PROGRAM).unwrap();
    let output = dir.join("main");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(&dir)
        .arg("compile")
        .arg(dir.join("main.ts"))
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );

    let dynamic = tool(&output, "readelf", &["-d", "-W"]);
    let needed: Vec<&str> = dynamic.lines().filter(|l| l.contains("(NEEDED)")).collect();
    assert!(
        !needed.iter().any(|l| l.contains("libm.so")),
        "libm.so is still NEEDED:\n{}",
        needed.join("\n")
    );
    let imports = tool(&output, "nm", &["-D", "--undefined-only"]);
    let libm_imports: Vec<&str> = imports
        .lines()
        .filter_map(|l| l.split_whitespace().last())
        .map(|sym| sym.split('@').next().unwrap_or(sym))
        .filter(|sym| LIBM_NAMES.contains(sym))
        .collect();
    assert!(
        libm_imports.is_empty(),
        "libm symbols imported: {libm_imports:?}"
    );

    let run = Command::new(&output).output().expect("run binary");
    assert!(
        run.status.success(),
        "binary failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), NODE_OUTPUT);
    let _ = std::fs::remove_dir_all(&dir);
}
