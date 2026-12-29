use super::{COMPILE_ENV_EXCLUSIONS, COMPILE_ENV_VARS, COMPILE_OPTIONS, compile_env_value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// A small lexical scanner: skip comments and treat strings as single tokens,
// so examples in documentation and embedded Rust/TypeScript are not env reads.
// Keep punctuation separate to accept spaces/newlines in paths and macro calls.
fn tokens(source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if bytes[i..].starts_with(b"//") {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if bytes[i..].starts_with(b"/*") {
            i += 2;
            let mut depth = 1;
            while i < bytes.len() && depth > 0 {
                if bytes[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if bytes[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else if bytes[i] == b'\'' && bytes.get(i + 1) == Some(&b'\\') {
            // Escaped character literals (including b'\"') must not start a string.
            let mut end = i + 3;
            while end < bytes.len() && bytes[end] != b'\'' && end - i < 16 {
                end += 1;
            }
            if bytes.get(end) == Some(&b'\'') {
                i = end + 1;
            } else {
                out.push("'".to_owned());
                i += 1;
            }
        } else if bytes[i] == b'\'' && i + 1 < bytes.len() {
            let end = i + 1 + source[i + 1..].chars().next().unwrap().len_utf8();
            if bytes.get(end) == Some(&b'\'') {
                i = end + 1;
            } else {
                // A lifetime, such as 'static, is punctuation plus a word.
                out.push("'".to_owned());
                i += 1;
            }
        } else {
            let start = i;
            // Raw strings, including arbitrary hash delimiters.
            let mut quote = i;
            if bytes[i] == b'r' {
                quote += 1;
                while quote < bytes.len() && bytes[quote] == b'#' {
                    quote += 1;
                }
            }
            if bytes[i] == b'r' && bytes.get(quote) == Some(&b'"') {
                let hashes = quote - start - 1;
                i = quote + 1;
                let content = i;
                while i < bytes.len() {
                    if bytes[i] == b'"'
                        && bytes.get(i + 1..i + 1 + hashes) == Some(&bytes[start + 1..quote])
                    {
                        break;
                    }
                    i += 1;
                }
                out.push(format!("\"{}\"", &source[content..i]));
                i = (i + 1 + hashes).min(bytes.len());
            } else if bytes[i] == b'"' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(bytes.len());
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                out.push(source[start..i].to_owned());
            } else if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                out.push(source[start..i].to_owned());
            } else {
                // Non-ASCII punctuation is irrelevant to the ASCII env names.
                let ch = source[i..].chars().next().unwrap();
                out.push(ch.to_string());
                i += ch.len_utf8();
            }
        }
    }
    out
}

/// The functions and closures of `source` that read the variable their first
/// parameter names: `fn switch_on(name: &str) -> bool { .. env::var(name) .. }`.
fn env_readers(source: &str) -> BTreeSet<String> {
    let tokens = tokens(source);
    let is = |i: usize, t: &str| tokens.get(i).map(String::as_str) == Some(t);
    let mut readers = BTreeSet::new();
    for i in 0..tokens.len() {
        // `fn NAME ( P : & str` or `let NAME = | P : & str`.
        let (name, param) = if is(i, "fn") && is(i + 2, "(") {
            (i + 1, i + 3)
        } else if is(i, "let") && is(i + 2, "=") && is(i + 3, "|") {
            (i + 1, i + 4)
        } else {
            continue;
        };
        if !(is(param + 1, ":") && is(param + 2, "&") && is(param + 3, "str")) {
            continue;
        }
        // Its body: up to the brace that closes the first one, or a closure's
        // semicolon without any.
        let (mut depth, mut j) = (0, param + 4);
        while j < tokens.len() {
            match tokens[j].as_str() {
                "{" => depth += 1,
                "}" if depth <= 1 => break,
                "}" => depth -= 1,
                ";" if depth == 0 => break,
                "var" | "var_os"
                    if is(j + 1, "(") && is(j + 2, &tokens[param]) && is(j + 3, ")") =>
                {
                    readers.insert(tokens[name].clone());
                }
                _ => {}
            }
            j += 1;
        }
    }
    readers
}

/// The `PERRY_*` names `source` reads, directly or through one of `readers`.
fn env_reads(source: &str, readers: &BTreeSet<String>) -> Vec<String> {
    let tokens = tokens(source);
    let mut found = Vec::new();
    // Resolve simple named string constants used as env-read arguments too.
    let mut constants = BTreeMap::new();
    for (i, token) in tokens.iter().enumerate() {
        if token != "const" {
            continue;
        }
        let Some(name) = tokens.get(i + 1) else {
            continue;
        };
        let mut j = i + 2;
        while j < tokens.len() && !matches!(tokens[j].as_str(), "=" | ";" | "{") {
            j += 1;
        }
        if tokens.get(j).map(String::as_str) == Some("=")
            && let Some(value) = tokens.get(j + 1).filter(|v| v.starts_with('"'))
        {
            constants.insert(name.as_str(), value.as_str());
        }
    }
    for (i, token) in tokens.iter().enumerate() {
        let mut j = i + 1;
        match token.as_str() {
            "var" | "var_os" | "env_flag" | "env_count" | "env_os" => {}
            // A crate-local reader function named `env` (wpfacts' provenance::env).
            "env" if tokens.get(j).map(String::as_str) == Some("(") => {}
            "env" | "option_env" if tokens.get(j).map(String::as_str) == Some("!") => {
                j += 1;
            }
            reader if readers.contains(reader) => {}
            _ => continue,
        }
        if !matches!(tokens.get(j).map(String::as_str), Some("(" | "{" | "[")) {
            continue;
        }
        let Some(name) = tokens
            .get(j + 1)
            .map(|s| constants.get(s.as_str()).copied().unwrap_or(s.as_str()))
            .and_then(|s| s.strip_prefix('"'))
            .and_then(|s| s.strip_suffix('"'))
        else {
            continue;
        };
        if name.starts_with("PERRY_")
            && name.len() > 6
            && name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        {
            found.push(name.to_owned());
        }
    }
    found
}

// Discover every workspace dependency the compiler can link, including optional,
// target and build dependencies. A newly linked crate joins the audit automatically.
fn compiler_crates(crates: &Path) -> Vec<PathBuf> {
    let mut manifests = BTreeMap::new();
    for entry in std::fs::read_dir(crates).expect("workspace crates") {
        let dir = entry.unwrap().path();
        let path = dir.join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        let manifest = toml::Value::Table(
            std::fs::read_to_string(path)
                .unwrap()
                .parse::<toml::Table>()
                .unwrap(),
        );
        let name = manifest["package"]["name"].as_str().unwrap().to_owned();
        manifests.insert(name, (dir, manifest));
    }
    let mut todo = vec!["perry".to_owned()];
    let mut seen = BTreeSet::new();
    let mut roots = Vec::new();
    while let Some(name) = todo.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let (dir, manifest) = &manifests[&name];
        roots.push(dir.clone());
        let mut tables = vec![manifest];
        if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
            tables.extend(targets.values());
        }
        for table in tables {
            for kind in ["dependencies", "build-dependencies"] {
                if let Some(deps) = table.get(kind).and_then(toml::Value::as_table) {
                    for (alias, dep) in deps {
                        let name = dep
                            .get("package")
                            .and_then(toml::Value::as_str)
                            .unwrap_or(alias);
                        if manifests.contains_key(name) {
                            todo.push(name.to_owned());
                        }
                    }
                }
            }
        }
    }
    roots
}

#[test]
fn env_read_scanner_handles_all_read_forms_without_scanning_examples() {
    let source = r####"
        std::env :: var (
            "PERRY_ONE");
        env::var_os( r#"PERRY_TWO"# );
        option_env! ("PERRY_THREE"); env!("PERRY_FOUR");
        var("PERRY_FIVE"); env_flag("PERRY_SIX");
        const NAMED: &str = "PERRY_SEVEN"; env::var_os(NAMED);
        env! { "PERRY_EIGHT" }; option_env!["PERRY_NINE"];
        // env::var("PERRY_COMMENT")
        /* /* nested */ env::var_os("PERRY_COMMENT") */
        let example = r###"env::var("PERRY_EXAMPLE")"###;
        let ordinary = "env::var(\"PERRY_EXAMPLE\")";
        let quote = '"'; let escaped = '\''; let byte_quote = b'"';
        env::var("OTHER_NAME"); env::var("PERRY_TEN");
        env_count("PERRY_ELEVEN"); env("PERRY_TWELVE"); env_os("PERRY_THIRTEEN");
        fn switch_on(name: &str) -> bool { if a { b } !matches!(env::var(name), Ok("0")) }
        super::switch_on("PERRY_FOURTEEN");
        let num = |key: &str, default: usize| { std::env::var(key).map_or(default, parse) };
        num("PERRY_FIFTEEN", 4);
        fn symbol(name: &str) -> String { env::var("HOME"); name.to_owned() }
        symbol("PERRY_NO_READ");
    "####;
    let readers = env_readers(source);
    assert_eq!(readers.iter().collect::<Vec<_>>(), ["num", "switch_on"]);
    assert_eq!(
        env_reads(source, &readers),
        [
            "PERRY_ONE",
            "PERRY_TWO",
            "PERRY_THREE",
            "PERRY_FOUR",
            "PERRY_FIVE",
            "PERRY_SIX",
            "PERRY_SEVEN",
            "PERRY_EIGHT",
            "PERRY_NINE",
            "PERRY_TEN",
            "PERRY_ELEVEN",
            "PERRY_TWELVE",
            "PERRY_THIRTEEN",
            "PERRY_FOURTEEN",
            "PERRY_FIFTEEN"
        ]
    );
}

#[test]
fn codegen_env_vars_are_build_cache_inputs() {
    let crates = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let roots = compiler_crates(&crates);
    assert!(
        roots.len() >= 18,
        "compiler dependency scan shrank unexpectedly"
    );
    let mut found = BTreeSet::new();
    let mut reads = 0;
    let mut sources = Vec::new();
    for root in roots {
        let mut stack = vec![root.join("src"), root.join("build.rs")];
        while let Some(path) = stack.pop() {
            if path.is_dir() {
                stack.extend(std::fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") && path.is_file() {
                sources.push(std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    // A reader may stand in another file than the call that names a switch.
    let readers: BTreeSet<_> = sources.iter().flat_map(|s| env_readers(s)).collect();
    assert!(readers.contains("switch_on"), "{readers:?}");
    for source in &sources {
        let names = env_reads(source, &readers);
        reads += names.len();
        found.extend(names);
    }
    // Experiments and compiler dependencies can be removed legitimately.
    // Check representative live reads (including the new diagnostic reader)
    // rather than freezing the historical inventory's cardinality. The root
    // count above and the scanner-form test still prevent a vacuous audit.
    for name in [
        "PERRY_ALLOW_EVAL",
        "PERRY_FACTS_MAX_WORK",
        "PERRY_FALLBACK_DIAG",
        "PERRY_LLVM_CLANG",
        "PERRY_UNBOXED_CLASS_FIELDS",
        "PERRY_FACTS_TA_ELEMENTS",
        "PERRY_TA_KEY_EXACT",
    ] {
        assert!(
            found.contains(name),
            "env audit missed live compiler read {name}"
        );
    }
    assert!(
        COMPILE_ENV_VARS.windows(2).all(|pair| pair[0] < pair[1]),
        "shared list must be sorted and unique"
    );
    let exclusions: BTreeSet<_> = COMPILE_ENV_EXCLUSIONS
        .iter()
        .map(|(name, reason)| {
            assert!(
                !reason.trim().is_empty() && !reason.contains('\n'),
                "missing one-line reason for {name}"
            );
            assert!(
                !COMPILE_ENV_VARS.contains(name),
                "{name} is both keyed and excluded"
            );
            assert!(found.contains(*name), "stale exclusion: {name}");
            *name
        })
        .collect();
    assert_eq!(
        exclusions.len(),
        COMPILE_ENV_EXCLUSIONS.len(),
        "duplicate exclusion"
    );
    let missing: Vec<_> = found
        .iter()
        .filter(|name| {
            !COMPILE_ENV_VARS.contains(&name.as_str()) && !exclusions.contains(name.as_str())
        })
        .collect();
    assert!(
        missing.is_empty(),
        "unregistered compiler env reads: {missing:?}; add to compile_env::COMPILE_ENV_VARS or COMPILE_ENV_EXCLUSIONS with a reason (#12582)"
    );
    eprintln!("compile env audit: {reads} reads, {} names", found.len());
}

/// The options stand in the list of variables, and their value comes from the
/// settings of the compile, never from the environment.
#[test]
fn the_options_of_the_compile_are_cache_inputs() {
    assert!(COMPILE_ENV_VARS.contains(&COMPILE_OPTIONS));
    assert!(std::env::var_os(COMPILE_OPTIONS).is_none());
    assert!(compile_env_value(COMPILE_OPTIONS).is_some());
}

// The reader audit also accepts documented exclusions. These switches change
// the generated code, so an exclusion would allow reuse across incompatible builds.
#[test]
fn optimization_switches_are_cache_inputs() {
    let required = [
        "PERRY_ARRAY_METHOD_TIERS",
        "PERRY_COLD_PATHS",
        "PERRY_FACTS_ARRAY_BASE",
        "PERRY_FACTS_ARRAY_FIELDS",
        "PERRY_FACTS_ARRAY_FLOOR",
        "PERRY_FACTS_ARRAY_LENGTHS",
        "PERRY_FACTS_ARRAY_METHOD_SITES",
        "PERRY_FACTS_ARRAY_REPS",
        "PERRY_FACTS_ARRAY_STORE",
        "PERRY_FACTS_ARRAY_TIER",
        "PERRY_FACTS_BOOLEANS",
        "PERRY_FACTS_BOUNDED_LOOPS",
        "PERRY_FACTS_CALL_KINDS",
        "PERRY_FACTS_CONST_ARRAYS",
        "PERRY_FACTS_CONST_NUMBERS",
        "PERRY_FACTS_DECLARED_GETTER_RESULTS",
        "PERRY_FACTS_DIRECT_NUMBER_CALLS",
        "PERRY_FACTS_EXACT_RULES",
        "PERRY_FACTS_FN_BASES",
        "PERRY_FACTS_HELD_LENGTHS",
        "PERRY_FACTS_INBOUNDS_READ",
        "PERRY_FACTS_INBOUNDS_STORE",
        "PERRY_FACTS_INSTANCE_NODES",
        "PERRY_FACTS_INT32_READS",
        "PERRY_FACTS_INT_BOUNDS",
        "PERRY_FACTS_KEY_SIGN",
        "PERRY_FACTS_LEAVING_WRITES",
        "PERRY_FACTS_LITERAL_STRINGS",
        "PERRY_FACTS_LOCAL_RANGES",
        "PERRY_FACTS_MAP_VALUES",
        "PERRY_FACTS_NAMED_LENGTHS",
        "PERRY_FACTS_NUMBER_BIRTHS",
        "PERRY_FACTS_OFFERED",
        "PERRY_FACTS_QUIET_SITES",
        "PERRY_FACTS_QUIET_STRINGS",
        "PERRY_FACTS_REACH_FOLDS",
        "PERRY_FACTS_REACH_GEN_MEMBERS",
        "PERRY_FACTS_REACH_HELD_KEYS",
        "PERRY_FACTS_REACH_ITER_CLOSE",
        "PERRY_FACTS_REACH_JSON_REPLACER",
        "PERRY_FACTS_REACH_NEW_TARGET",
        "PERRY_FACTS_REACH_PROTO_ACCESSORS",
        "PERRY_FACTS_REACH_SPREAD_ARGS",
        "PERRY_FACTS_REACH_STEP_DONE",
        "PERRY_FACTS_REACH_THENABLE",
        "PERRY_FACTS_SABOTAGE",
        "PERRY_FACTS_SLICE_BIRTHS",
        "PERRY_FACTS_SUM_GUARD",
        "PERRY_FACTS_TYPED_ARRAY_SITES",
        "PERRY_FACTS_VALUE_RECORDS",
        "PERRY_FACTS_WALK_INDEXED",
        "PERRY_FACTS_WIDE_KEYS",
        "PERRY_FACTS_WIDE_RUNGS",
        "PERRY_INLINE_PURE_ARGS",
        "PERRY_INT32_OPERANDS",
        "PERRY_INT32_SHADOWS",
        "PERRY_INT_PRODUCTS",
        "PERRY_INT_RANGE_EXACT",
        "PERRY_LIST_BIRTH_CAPACITY",
        "PERRY_LOOP_POLL_DIAG",
        "PERRY_NUMBER_STORE_ARM",
        "PERRY_PROLOGUE_COST",
        "PERRY_PUSH_METHOD_TIERS",
        "PERRY_REALM_TWO_PHASE",
        "PERRY_REP_DEFAULT",
        "PERRY_REST_DEFAULT",
        "PERRY_REST_DEFAULT_NUMBER_KEY",
        "PERRY_SHIFT_COUNT_MASK",
        "PERRY_SIG_NUMBER_INDEX",
        "PERRY_SIG_SIGNED_INDEX",
        "PERRY_SMALL_STRINGS",
        "PERRY_UNSIGNED_BOUND",
    ];
    let missing: Vec<_> = required
        .into_iter()
        .filter(|name| !COMPILE_ENV_VARS.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "missing compile cache inputs: {missing:?}"
    );
}
