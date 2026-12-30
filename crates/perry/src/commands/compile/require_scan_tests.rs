//! The scans against the regular expressions they stand for.

use perry_perex::tooling::{Regex, escape};

use super::{declares_require, literal_calls, require_text_calls};

fn by_regex(source: &str, callee: &str) -> Vec<(usize, usize, String)> {
    let re = Regex::new(&format!(
        r#"(?m)(?:^|[^A-Za-z0-9_$\.])(?P<call>{}\s*\(\s*['"](?P<spec>[^'"]+)['"]\s*\))"#,
        escape(callee)
    ))
    .unwrap();
    re.captures_iter(source)
        .map(|cap| {
            let (call, spec) = (cap.name("call").unwrap(), cap.name("spec").unwrap());
            (call.start(), call.end(), spec.as_str().to_string())
        })
        .collect()
}

fn text_calls_by_regex(source: &str) -> Vec<(usize, usize, String)> {
    let re = Regex::new(r#"require\s*\(\s*['"]([^'"]+)['"]\s*,?\s*\)"#).unwrap();
    re.captures_iter(source)
        .map(|cap| {
            let (call, spec) = (cap.get(0).unwrap(), cap.get(1).unwrap());
            (call.start(), call.end(), spec.as_str().to_string())
        })
        .collect()
}

fn declares_by_regex(source: &str) -> bool {
    Regex::new(r#"(?m)^[^\S\n]*(?:function\s+require\s*\(|(?:const|let|var)\s+require\b)"#)
        .unwrap()
        .is_match(source)
}

fn rows(calls: Vec<super::LiteralCall<'_>>) -> Vec<(usize, usize, String)> {
    calls
        .into_iter()
        .map(|call| (call.start, call.end, call.spec.to_string()))
        .collect()
}

fn check(source: &str, callees: &[&str]) {
    for callee in callees {
        assert_eq!(
            rows(literal_calls(source, callee)),
            by_regex(source, callee),
            "calls of {callee} in {source:?}"
        );
    }
    assert_eq!(
        rows(require_text_calls(source)),
        text_calls_by_regex(source),
        "require text in {source:?}"
    );
    assert_eq!(
        declares_require(source),
        declares_by_regex(source),
        "declaration in {source:?}"
    );
}

const CALLEES: [&str; 4] = [
    "require",
    "require.resolve",
    "load",
    "createRequire(import.meta.url)",
];

#[test]
fn fixtures_agree() {
    for source in [
        "",
        "require",
        "require('a')",
        "\nrequire('a')",
        "x\r\nrequire(\"a\");\r\n",
        "// require('a')\n/* require('b') */ require(/* c */'c')",
        "`${require('a')} require('b')`",
        "const s = \"require('a')\"; require('b');",
        "import { createRequire } from 'module';\nconst load = createRequire(import.meta.url);\nload('./a'); reload('./b'); o.load('./c'); load . call('./d');",
        "createRequire(import.meta.url)('./a')",
        "const require = createRequire(import.meta.url);\nrequire('./a');",
        "require\n  (\n  './a'\n  )",
        "require(\n'./a',\n)",
        "require('a')require('b')",
        "require('a')\nrequire('b');require('c')",
        "require('a\nb')",
        "require('a\")",
        "require('')",
        "require('require(\"a\")')",
        "require(\"unexpected require(\" + x + \")\")",
        "o.require('a'); $require('b'); _require('c'); \u{e9}require('d'); 1require('e')",
        "require.resolve('a'); o.require.resolve('b'); require . resolve('c')",
        "require\u{a0}(\u{2028}'a'\u{85})",
        "require\u{feff}('a')",
        "function require(a) {}",
        "  function\nrequire\n(a) {}",
        "a; function require(a) {}",
        "async function require(a) {}",
        "export const require = 1",
        "\t let\u{3000}require",
        "var a, require = 1",
        "var require\u{e9} = 1",
        "var require\u{301} = 1",
        "var require\u{2003}= 1",
        "var require$ = 1",
        "var require2 = 1",
        "outlet require",
        "\u{a0}const require;",
        "const{require}=x",
        "let require",
        "\r let require;",
    ] {
        check(source, &CALLEES);
    }
}

/// Every sequence of up to five pieces of the patterns.
#[test]
fn piece_sequences_agree() {
    const PIECES: [&str; 13] = [
        "require", ".resolve", "(", ")", "'", "\"", "a", " ", "\n", ",", "let", "function",
        "\u{a0}",
    ];
    // Compiled once: the pattern is what the sequences vary under.
    let calls = Regex::new(
        r#"(?m)(?:^|[^A-Za-z0-9_$\.])(?P<call>require\s*\(\s*['"](?P<spec>[^'"]+)['"]\s*\))"#,
    )
    .unwrap();
    let text = Regex::new(r#"require\s*\(\s*['"]([^'"]+)['"]\s*,?\s*\)"#).unwrap();
    let declares =
        Regex::new(r#"(?m)^[^\S\n]*(?:function\s+require\s*\(|(?:const|let|var)\s+require\b)"#)
            .unwrap();
    let mut answers = [0usize; 3];
    let mut compare = |source: &str| {
        let expected: Vec<_> = calls
            .captures_iter(source)
            .map(|cap| {
                let (call, spec) = (cap.name("call").unwrap(), cap.name("spec").unwrap());
                (call.start(), call.end(), spec.as_str().to_string())
            })
            .collect();
        answers[0] += expected.len();
        assert_eq!(
            rows(literal_calls(source, "require")),
            expected,
            "{source:?}"
        );
        let expected: Vec<_> = text
            .captures_iter(source)
            .map(|cap| {
                let (call, spec) = (cap.get(0).unwrap(), cap.get(1).unwrap());
                (call.start(), call.end(), spec.as_str().to_string())
            })
            .collect();
        answers[1] += expected.len();
        assert_eq!(rows(require_text_calls(source)), expected, "{source:?}");
        let expected = declares.is_match(source);
        answers[2] += usize::from(expected);
        assert_eq!(declares_require(source), expected, "{source:?}");
    };
    // The declaration needs the pieces before the name, a call those after it.
    for a in PIECES {
        for b in PIECES {
            for c in PIECES {
                compare(&format!("{a}{b}{c}require"));
                compare(&format!("{a}{b}require{c}"));
                compare(&format!("{a}{b}require{c}("));
                for d in PIECES {
                    compare(&format!("{a}require({b}a{c}{d})"));
                    compare(&format!("require{a}'{b}'{c}{d}require('a')"));
                }
            }
        }
    }
    assert!(answers.iter().all(|n| *n > 0), "{answers:?}");
}
