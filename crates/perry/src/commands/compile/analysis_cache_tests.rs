use super::*;
use perry_wpfacts::ProgramFacts;
use std::path::PathBuf;

const MAIN: &str = "import { twice } from './dep';\n\
     class Box { v: number; constructor(v: number) { this.v = v; } get(): number { return this.v; } }\n\
     const boxes = [new Box(1), new Box(2)];\n\
     let sum = 0;\n\
     for (const b of boxes) sum += twice(b.get());\n\
     console.log(sum, { a: 1, b: 'x' }.b);\n";
const DEP: &str = "export function twice(n: number) { return n * 2; }\n";

struct Build {
    files: Vec<(&'static str, String)>,
    target: Option<&'static str>,
    cfg: FactsConfig,
}

impl Build {
    fn new() -> Self {
        Self {
            files: vec![("main.ts", MAIN.into()), ("dep.ts", DEP.into())],
            target: None,
            cfg: FactsConfig {
                roots: vec!["main.ts".into()],
                export_sources: [("main.ts".into(), [("./dep".into(), "dep.ts".into())].into())]
                    .into(),
                ..Default::default()
            },
        }
    }

    /// The facts, and whether they were taken over from an earlier build.
    fn run(&self, dir: &Path) -> (ProgramFacts, bool) {
        let modules: Vec<_> = self
            .files
            .iter()
            .map(|(path, text)| {
                let ast = perry_parser::parse_typescript(text, path).expect("parse");
                let hir = perry_hir::lower_module(&ast, path, path).expect("lower");
                (path.to_string(), hir)
            })
            .collect();
        let list: Vec<_> = modules.iter().map(|(p, m)| (p.clone(), m)).collect();
        let kept = KeptAnalysis::open("facts", dir, self.target, &list, &self.cfg, None);
        let reused = kept
            .as_ref()
            .and_then(KeptAnalysis::load)
            .and_then(|bytes| ProgramFacts::from_bytes(&bytes, &list));
        if let Some(facts) = reused {
            return (facts, true);
        }
        let facts = perry_wpfacts::compute(&list, &self.cfg);
        if let Some(kept) = kept {
            kept.keep(&facts.to_bytes().expect("a finished analysis"))
                .expect("keep");
        }
        (facts, false)
    }

    fn reuses(&self, dir: &Path) -> bool {
        self.run(dir).1
    }
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let store = std::fs::read_dir(dir.join("ir-objects/host")).expect("store");
    store.map(|entry| entry.unwrap().path()).collect()
}

#[test]
fn the_same_program_takes_the_same_facts_over() {
    let dir = tempfile::tempdir().unwrap();
    let (first, reused) = Build::new().run(dir.path());
    assert!(!reused);
    let (second, reused) = Build::new().run(dir.path());
    assert!(reused);
    assert!(!second.sites.is_empty() && !second.templates.is_empty());
    assert_eq!(first.to_bytes(), second.to_bytes());
    assert_eq!(first.bindings.len(), second.bindings.len());
    for (a, b) in first.bindings.iter().zip(&second.bindings) {
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
    }
}

/// The text of the body each call of a prototype function runs, by key.
fn called(build: &Build, facts: &ProgramFacts) -> Vec<(String, Option<String>)> {
    let mut calls = Vec::new();
    for site in facts.sites.iter().filter(|s| s.is_call && s.key != "log") {
        let body = site.proto_body.as_ref().map(|b| {
            let path = &facts.module_paths[b.module as usize];
            let (_, text) = build.files.iter().find(|(p, _)| p == path).expect("module");
            let ast = perry_parser::parse_typescript(text, path).expect("parse");
            let hir = perry_hir::lower_module(&ast, path, path).expect("lower");
            let mut found = Vec::new();
            perry_hir::tdz_check::for_each_module_expr(&hir, &mut |e| {
                if let perry_hir::Expr::Closure { func_id, body, .. } = e
                    && *func_id == b.func_id
                    && let [perry_hir::Stmt::Return(Some(perry_hir::Expr::String(text)), ..)] =
                        &body[..]
                {
                    found.push(text.clone());
                }
            });
            assert_eq!(found.len(), 1, "one body {}", b.func_id);
            found.remove(0)
        });
        calls.push((site.key.clone(), body));
    }
    calls.sort();
    calls
}

/// R-PROTO-CALL names a body by its number: a result taken over names the body
/// of this program, and an edit that renumbers the bodies has its own result.
#[test]
fn a_prototype_call_taken_over_runs_the_body_of_this_program() {
    const ONE: &str = "P.prototype.one = function () { return 'one'; };\n";
    const TWO: &str = "P.prototype.two = function () { return 'two'; };\n";
    let program = |stores: &str, dep: &str| {
        let mut build = Build::new();
        build.files[0].1 = format!(
            "import {{ twice }} from './dep';\nfunction P() {{}}\n{stores}\
             console.log(twice(1), new P().one(), new P().two());\n"
        );
        build.files[1].1 = dep.into();
        build
    };
    let both = format!("{ONE}{TWO}");
    let zero = "P.prototype.zero = function () { return 'zero'; };\n";
    let more = format!("const f = [() => 'x', () => 'y'];\n{DEP}console.log(f.length);\n");
    let dir = tempfile::tempdir().unwrap();
    let edits = [
        (
            "the program",
            program(&both, DEP),
            [Some("one"), Some("two")],
        ),
        (
            "another body",
            program(&both.replace("'one'", "'ONE'"), DEP),
            [Some("ONE"), Some("two")],
        ),
        (
            "a method before",
            program(&format!("{zero}{both}"), DEP),
            [Some("one"), Some("two")],
        ),
        ("a store less", program(ONE, DEP), [Some("one"), None]),
        (
            "bodies in another module",
            program(&both, &more),
            [Some("one"), Some("two")],
        ),
    ];
    for (what, build, want) in &edits {
        let (first, reused) = build.run(dir.path());
        assert!(!reused, "{what}");
        let (second, reused) = build.run(dir.path());
        assert!(reused, "{what}, again");
        let cold = build.run(tempfile::tempdir().unwrap().path()).0;
        assert_eq!(second.to_bytes(), cold.to_bytes(), "{what}");
        let want = ["one", "two"].into_iter().zip(want);
        let want: Vec<_> = want
            .map(|(key, body)| (key.to_owned(), body.map(str::to_owned)))
            .collect();
        for facts in [&first, &second] {
            assert_eq!(called(build, facts), want, "{what}");
        }
    }
}

#[test]
fn every_change_of_an_input_analyses_again() {
    let dir = tempfile::tempdir().unwrap();
    Build::new().run(dir.path());
    type Change = (&'static str, fn(&mut Build));
    let changes: [Change; 9] = [
        ("one line", |b| {
            b.files[0].1 = MAIN.replace("new Box(2)", "new Box(3)")
        }),
        ("code that moved", |b| b.files[0].1 = format!("\n{MAIN}")),
        ("a dependency", |b| {
            b.files[1].1 = DEP.replace("n * 2", "n + n")
        }),
        ("another module", |b| {
            b.files.push(("more.ts", "export const x = 1;".into()))
        }),
        ("another path", |b| b.files[1].0 = "other.ts"),
        ("the target", |b| b.target = Some("linux")),
        ("a setting", |b| b.cfg.no_const_numbers = true),
        ("the roots", |b| b.cfg.roots.push("dep.ts".into())),
        ("a resolution", |b| b.cfg.export_sources.clear()),
    ];
    for (what, change) in changes {
        let mut build = Build::new();
        change(&mut build);
        assert!(!build.reuses(dir.path()), "{what}");
        assert!(build.reuses(dir.path()), "{what}, again");
    }
    assert!(Build::new().reuses(dir.path()));
}

#[test]
fn a_variable_analyses_again_and_a_diagnostic_one_keeps_nothing() {
    let dir = tempfile::tempdir().unwrap();
    Build::new().run(dir.path());
    unsafe { std::env::set_var("PERRY_FACTS_INT_WEBS", "0") };
    assert!(!Build::new().reuses(dir.path()));
    unsafe { std::env::remove_var("PERRY_FACTS_INT_WEBS") };
    assert!(Build::new().reuses(dir.path()));
    for name in [
        "PERRY_FACTS_REPORT",
        "PERRY_NO_CACHE",
        "PERRY_OBJECT_CACHE_BUILD_ID",
        "PERRY_CHECK_UNIT_CACHE",
    ] {
        unsafe { std::env::set_var(name, "1") };
        assert!(!Build::new().reuses(dir.path()), "{name}");
        unsafe { std::env::remove_var(name) };
        assert!(Build::new().reuses(dir.path()), "without {name}");
    }
}

#[test]
fn a_damaged_or_half_written_file_analyses_again() {
    let dir = tempfile::tempdir().unwrap();
    let (facts, _) = Build::new().run(dir.path());
    let [path] = &entries(dir.path())[..] else {
        panic!("one entry");
    };
    let whole = std::fs::read(path).unwrap();
    let mut damaged = whole.clone();
    damaged[whole.len() / 2] ^= 1;
    let half = whole[..whole.len() / 2].to_vec();
    for (what, bytes) in [("damaged", damaged), ("half", half), ("empty", Vec::new())] {
        std::fs::write(path, bytes).unwrap();
        let (again, reused) = Build::new().run(dir.path());
        assert!(!reused, "{what}");
        assert_eq!(again.to_bytes(), facts.to_bytes(), "{what}");
        assert_eq!(std::fs::read(path).unwrap(), whole, "{what}: mended");
    }
}

#[test]
fn a_check_fails_on_a_kept_result_that_is_another() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = FactsConfig::default();
    let open = || KeptAnalysis::open("facts", dir.path(), None, &[], &cfg, None).unwrap();
    open().keep(b"one").unwrap();
    unsafe { std::env::set_var("PERRY_CHECK_UNIT_CACHE", "1") };
    assert!(open().load().is_none());
    assert!(open().keep(b"one").is_ok());
    assert!(open().keep(b"two").is_err());
}

/// A variable the analysis reads is in the name of its result or turns the
/// reuse off.
#[test]
fn no_variable_of_the_analysis_goes_unseen() {
    fn read(dir: &Path, names: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if path.is_dir() && name != "tests" {
                read(&path, names);
            } else if name.ends_with(".rs") && !name.contains("tests") {
                let text = std::fs::read_to_string(&path).unwrap();
                let quoted = text.split('"').filter(|part| part.starts_with("PERRY_"));
                names.extend(quoted.map(str::to_owned));
            }
        }
    }
    let mut names = Vec::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../perry-wpfacts/src");
    read(&source, &mut names);
    assert!(names.len() > 100, "{}", names.len());
    // A word of a report, not a variable.
    names.retain(|name| name != "PERRY_FALSE_PROOF");
    names.retain(|name| {
        name.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    });
    for name in names {
        assert!(
            COMPILE_ENV_VARS.contains(&name.as_str()) || is_diagnostic(&name),
            "{name}"
        );
    }
}
