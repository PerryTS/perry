//! What a new user does wrong first: each mistake ends the command with 1 and
//! names the file, or what to do.

use std::path::Path;
use std::process::Command;

fn fails(folder: &Path, args: &[&str]) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(folder)
        .args(args)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&result.stderr).into_owned();
    assert_eq!(result.status.code(), Some(1), "{args:?}: {text}");
    assert!(!text.contains(r"\\?\"), "{text}");
    text
}

#[test]
fn a_mistake_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    std::fs::write(folder.join("ok.ts"), "console.log(1);\n").unwrap();
    let broken = "const a = 1;\nconst b = ;\n";
    std::fs::write(folder.join("broken.ts"), broken).unwrap();
    let marked = "\u{feff}const a = 1;\n) + 2;\n";
    std::fs::write(folder.join("marked.ts"), marked).unwrap();
    let cases: [(&[&str], &[&str]); 9] = [
        (&["compile", "gone.ts"], &["File not found: gone.ts"]),
        (&["check", "gone.ts"], &["File not found: gone.ts"]),
        (&["compile", "."], &["No main.ts found", "Name the file"]),
        (
            &["compile", "broken.ts"],
            &["Expression expected", "broken.ts:2:11", "const b = ;"],
        ),
        (
            &["check", "broken.ts"],
            &["Expression expected", "broken.ts:2:11", "const b = ;"],
        ),
        (&["compile", "marked.ts"], &["marked.ts:2:1", ") + 2;"]),
        (&["check", "marked.ts"], &["marked.ts:2:1", ") + 2;"]),
        (
            &["compile", "ok.ts", "--target", "linus", "-o", "new/app"],
            &["Did you mean `linux`?"],
        ),
        (
            &["compile", "ok.ts", "-o", "ok.ts/app"],
            &["Cannot create the output folder ok.ts"],
        ),
    ];
    for (args, parts) in cases {
        let text = fails(folder, args);
        for part in parts {
            assert!(text.contains(part), "{args:?} without {part:?}: {text}");
        }
    }
    assert!(!folder.join("new").exists(), "a folder for a wrong target");
}

#[test]
fn a_missing_output_folder_is_made() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("ok.ts"), "console.log(1);\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .args(["compile", "ok.ts", "--no-link", "-o", "a/b/app"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{text}");
    assert!(dir.path().join("a/b").is_dir());
}
