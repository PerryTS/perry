use super::{COMPILE_ENV_EXCLUSIONS, COMPILE_ENV_VARS};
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
        if tokens.get(j).map(String::as_str) == Some("=") {
            if let Some(value) = tokens.get(j + 1).filter(|v| v.starts_with('"')) {
                constants.insert(name.as_str(), value.as_str());
            }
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
        roots.len() >= 24,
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

/// The element-rep facts' switches change emitted code, so each one keys
/// both caches (DESIGN-p4l1 §5.2): `=0` must never reuse an `=1` object.
#[test]
fn array_fact_switches_are_cache_inputs() {
    for name in [
        "PERRY_FACTS_ARRAY_BASE",
        "PERRY_FACTS_FN_BASES",
        "PERRY_FACTS_WALK_INDEXED",
        "PERRY_FACTS_ARRAY_FIELDS",
        "PERRY_FACTS_ARRAY_FLOOR",
        "PERRY_FACTS_ARRAY_LENGTHS",
        "PERRY_FACTS_ARRAY_REPS",
        "PERRY_FACTS_ARRAY_TIER",
        "PERRY_FACTS_CONST_ARRAYS",
        "PERRY_FACTS_SABOTAGE",
    ] {
        assert!(
            COMPILE_ENV_VARS.contains(&name),
            "{name} must key the compile caches"
        );
    }
}

/// N6: the module-const switch changes the facts' intervals and the reads
/// codegen emits, so `=0` must never reuse an `=1` object.
#[test]
fn const_number_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_CONST_NUMBERS"),
        "PERRY_FACTS_CONST_NUMBERS must key the compile caches"
    );
}

/// R1: the range-tightening switches change the facts' intervals (and with
/// them in-floor reads and int32 locals), so `=0` must never reuse an `=1`
/// object.
#[test]
fn range_tightening_switches_are_cache_inputs() {
    for name in ["PERRY_FACTS_EXACT_RULES", "PERRY_FACTS_LEAVING_WRITES"] {
        assert!(
            COMPILE_ENV_VARS.contains(&name),
            "{name} must key the compile caches"
        );
    }
}

/// N10: the unsigned-bound switch changes the element reads' and stores'
/// key admission (the sign test in front of the bound), so `=0` must never
/// reuse an `=1` object.
#[test]
fn unsigned_bound_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_UNSIGNED_BOUND"),
        "PERRY_UNSIGNED_BOUND must key the compile caches"
    );
}

/// Key signs: the switch changes the exported facts and every element site
/// that consumes its key's interval, so `=0` must never reuse an `=1` object.
#[test]
fn key_sign_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_KEY_SIGN"),
        "PERRY_FACTS_KEY_SIGN must key the compile caches"
    );
}

/// Held lengths: the switch changes the exported facts and every loop that
/// holds an Array local's length across its calls, so `=0` must never reuse
/// an `=1` object.
#[test]
fn held_lengths_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_HELD_LENGTHS"),
        "PERRY_FACTS_HELD_LENGTHS must key the compile caches"
    );
}

/// Instance nodes: the switch changes every binding fact of a summarized
/// body (`bindings::BindingNodes`), so `=0` must never reuse an `=1` object.
#[test]
fn instance_nodes_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_INSTANCE_NODES"),
        "PERRY_FACTS_INSTANCE_NODES must key the compile caches"
    );
}

/// Named lengths: the switch changes the exported facts and every loop
/// without calls that keeps `a.length` beside a store through another name,
/// so `=0` must never reuse an `=1` object.
#[test]
fn named_lengths_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_NAMED_LENGTHS"),
        "PERRY_FACTS_NAMED_LENGTHS must key the compile caches"
    );
}

/// Typed-array method sites: the switch changes the exported facts and
/// every method call on a receiver annotated a typed array, so `=0` must
/// never reuse an `=1` object.
#[test]
fn typed_array_sites_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_TYPED_ARRAY_SITES"),
        "PERRY_FACTS_TYPED_ARRAY_SITES must key the compile caches"
    );
}

/// Array method sites: the switch changes the exported facts and every
/// by-name Array method call that drops its run-time guard, so `=0` must
/// never reuse an `=1` object.
#[test]
fn array_method_sites_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_ARRAY_METHOD_SITES"),
        "PERRY_FACTS_ARRAY_METHOD_SITES must key the compile caches"
    );
}

/// Quiet sites: the switch changes the exported facts and every loop
/// without calls that keeps `a.length` beside a read, store or operator
/// that may run program code, so `=0` must never reuse an `=1` object.
#[test]
fn quiet_sites_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_QUIET_SITES"),
        "PERRY_FACTS_QUIET_SITES must key the compile caches"
    );
}

/// Quiet sites over Strings: the switch decides whether a String's code
/// unit counts as a primitive operand (a loop keeps its length on that
/// word), so `=0` must never reuse an `=1` object.
#[test]
fn quiet_strings_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_QUIET_STRINGS"),
        "PERRY_FACTS_QUIET_STRINGS must key the compile caches"
    );
}

/// Activation reach, name-keyed folds: the switch changes which bodies the
/// solve calls active (and every fact that follows from what they do), so
/// `=0` must never reuse an `=1` object.
#[test]
fn reach_folds_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_FOLDS"),
        "PERRY_FACTS_REACH_FOLDS must key the compile caches"
    );
}

/// The calls of a `JSON.stringify` replacer function: the switch changes
/// which objects the solve sees stored into, so `=0` must never reuse an
/// `=1` object.
#[test]
fn reach_json_replacer_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_JSON_REPLACER"),
        "PERRY_FACTS_REACH_JSON_REPLACER must key the compile caches"
    );
}

/// Activation reach, the `done` read of a step result: the switch changes
/// which bodies the solve calls active, so `=0` must never reuse an `=1`
/// object.
#[test]
fn reach_step_done_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_STEP_DONE"),
        "PERRY_FACTS_REACH_STEP_DONE must key the compile caches"
    );
}

/// Activation reach, the new target of `Reflect.construct`: the switch
/// changes which bodies the solve calls active, so `=0` must never reuse an
/// `=1` object.
#[test]
fn reach_new_target_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_NEW_TARGET"),
        "PERRY_FACTS_REACH_NEW_TARGET must key the compile caches"
    );
}

/// Activation reach, spread arguments of built-in rules: the switch changes
/// which bodies the solve calls active, so `=0` must never reuse an `=1`
/// object.
#[test]
fn reach_spread_args_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_SPREAD_ARGS"),
        "PERRY_FACTS_REACH_SPREAD_ARGS must key the compile caches"
    );
}

/// Activation reach, IteratorClose by a built-in consumer: the switch
/// changes which bodies the solve calls active, so `=0` must never reuse an
/// `=1` object.
#[test]
fn reach_iter_close_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_ITER_CLOSE"),
        "PERRY_FACTS_REACH_ITER_CLOSE must key the compile caches"
    );
}

/// Activation reach, a generator object's inherited members: the switch
/// changes which bodies the solve calls active, so `=0` must never reuse an
/// `=1` object.
#[test]
fn reach_gen_members_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_GEN_MEMBERS"),
        "PERRY_FACTS_REACH_GEN_MEMBERS must key the compile caches"
    );
}

/// Activation reach, thenable adoption: the switch changes which bodies the
/// solve calls active, so `=0` must never reuse an `=1` object.
#[test]
fn reach_thenable_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_REACH_THENABLE"),
        "PERRY_FACTS_REACH_THENABLE must key the compile caches"
    );
}

/// Activation reach, members on a built-in prototype (class H): each switch
/// changes which bodies the solve calls active (the realm table's `held`
/// rows; an accessor on a built-in prototype), so `=0` must never reuse an
/// `=1` object.
#[test]
fn reach_proto_member_switches_are_cache_inputs() {
    for name in [
        "PERRY_FACTS_REACH_HELD_KEYS",
        "PERRY_FACTS_REACH_PROTO_ACCESSORS",
    ] {
        assert!(
            COMPILE_ENV_VARS.contains(&name),
            "{name} must key the compile caches"
        );
    }
}

/// Literal strings: the switch changes the exported facts and every store
/// and alias that drops its string demote, so `=0` must never reuse an `=1`
/// object.
#[test]
fn literal_strings_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_LITERAL_STRINGS"),
        "PERRY_FACTS_LITERAL_STRINGS must key the compile caches"
    );
}

/// The list birth capacity: the switch (and its slot count) changes the
/// exported facts and every `let x = []` birth that reserves them, so `=0`
/// must never reuse an object built with a capacity.
#[test]
fn list_birth_capacity_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_LIST_BIRTH_CAPACITY"),
        "PERRY_LIST_BIRTH_CAPACITY must key the compile caches"
    );
}

/// Bounded loops: the switch decides which loops keep their back-edge polls,
/// so `=0` must never reuse an `=1` object; the probe line is keyed with it.
#[test]
fn bounded_loops_switch_is_a_cache_input() {
    for name in ["PERRY_FACTS_BOUNDED_LOOPS", "PERRY_LOOP_POLL_DIAG"] {
        assert!(
            COMPILE_ENV_VARS.contains(&name),
            "{name} must key the compile caches"
        );
    }
}

/// Wide keys: the switch changes the exported facts and every element site
/// that converts a wide key without the normalizer, so `=0` must never reuse
/// an `=1` object.
#[test]
fn wide_keys_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_WIDE_KEYS"),
        "PERRY_FACTS_WIDE_KEYS must key the compile caches"
    );
}

/// The number-over-number store arm: the switch changes every guarded element
/// store of a Number, so `=0` must never reuse an `=1` object.
#[test]
fn number_store_arm_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_NUMBER_STORE_ARM"),
        "PERRY_NUMBER_STORE_ARM must key the compile caches"
    );
}

/// Proven Numbers are born raw (P3 B4b): the switch decides which births
/// test a raw-`f64` lane's value, so `=0` must never reuse an `=1` object.
#[test]
fn number_births_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_NUMBER_BIRTHS"),
        "PERRY_FACTS_NUMBER_BIRTHS must key the compile caches"
    );
}

/// The rep-keyed element store: the switch changes every runtime-key store
/// into an Array the facts give Number elements, so `=0` must never reuse an
/// `=1` object.
#[test]
fn array_store_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_ARRAY_STORE"),
        "PERRY_FACTS_ARRAY_STORE must key the compile caches"
    );
}

/// A Map's values apart from its keys: the switch changes what `get`
/// returns in the facts, and with it reps and typed signatures, so `=0`
/// must never reuse an `=1` object.
#[test]
fn map_values_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_MAP_VALUES"),
        "PERRY_FACTS_MAP_VALUES must key the compile caches"
    );
}

/// Plain `slice` births: the switch changes the exported array reps, so `=0`
/// must never reuse an `=1` object.
#[test]
fn slice_births_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_SLICE_BIRTHS"),
        "PERRY_FACTS_SLICE_BIRTHS must key the compile caches"
    );
}

/// Booleans: the switch changes how the truthiness of a proven Boolean is
/// lowered, so `=0` must never reuse an `=1` object.
#[test]
fn booleans_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_BOOLEANS"),
        "PERRY_FACTS_BOOLEANS must key the compile caches"
    );
}

/// In-bounds reads: the switch changes which reads may yield `undefined`
/// and which reads lose their bound and hole tests, so `=0` must never
/// reuse an `=1` object.
#[test]
fn inbounds_read_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_INBOUNDS_READ"),
        "PERRY_FACTS_INBOUNDS_READ must key the compile caches"
    );
}

/// In-bounds index stores: the switch changes which Arrays iterate without
/// `undefined`, and with it the exported reps and typed signatures, so `=0`
/// must never reuse an `=1` object.
#[test]
fn inbounds_store_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_INBOUNDS_STORE"),
        "PERRY_FACTS_INBOUNDS_STORE must key the compile caches"
    );
}

/// `a[k] ?? <literal>` over an Array of Numbers: the switch changes the
/// read's lowering, so `=0` must never reuse an `=1` object.
#[test]
fn rep_default_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_REP_DEFAULT"),
        "PERRY_REP_DEFAULT must key the compile caches"
    );
}

/// Typed `set`: the signed-index switch decides which methods get a typed
/// body in place of their index clones, so `=0` must never reuse an `=1`
/// object.
#[test]
fn signed_index_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_SIG_SIGNED_INDEX"),
        "PERRY_SIG_SIGNED_INDEX must key the compile caches"
    );
}

/// The number-index switch decides whether a method with an F64 index
/// parameter gets a typed body in place of its index clones, and its
/// companion how `a[k] ?? <int32>` is lowered for a Number key, so `=0` must
/// never reuse an `=1` object.
#[test]
fn number_index_switches_are_cache_inputs() {
    for name in ["PERRY_SIG_NUMBER_INDEX", "PERRY_REST_DEFAULT_NUMBER_KEY"] {
        assert!(
            COMPILE_ENV_VARS.contains(&name),
            "{name} must key the compile caches"
        );
    }
}

/// The two-phase realm switch decides which runtime entry a static global
/// read calls and whether the entry announces the mode, so an object compiled
/// with it must never be reused without it.
#[test]
fn realm_two_phase_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_REALM_TWO_PHASE"),
        "PERRY_REALM_TWO_PHASE must key the compile caches"
    );
}

/// The local-range switch decides whether codegen's range proofs read the
/// facts' interval of an int32 local, so `=0` must never reuse an `=1`
/// object.
#[test]
fn local_ranges_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_LOCAL_RANGES"),
        "PERRY_FACTS_LOCAL_RANGES must key the compile caches"
    );
}

/// The int32-operand switches decide whether a bitwise operator over an
/// I32 lane or an int32 element read is lowered in i32, so `=0` must never
/// reuse an `=1` object.
#[test]
fn int32_operand_switches_are_cache_inputs() {
    for name in [
        "PERRY_FACTS_INT32_READS",
        "PERRY_INT32_OPERANDS",
        "PERRY_INT32_SHADOWS",
        "PERRY_INT_PRODUCTS",
    ] {
        assert!(
            COMPILE_ENV_VARS.contains(&name),
            "{name} must key the compile caches"
        );
    }
}

/// The double-exact range rules: the facts' interval bounds, codegen's own
/// range proofs and the mask of an i32 shift count each change the emitted
/// code, so `=0` must never reuse an `=1` object.
#[test]
fn double_exact_range_switches_are_cache_inputs() {
    for name in [
        "PERRY_FACTS_INT_BOUNDS",
        "PERRY_FACTS_SUM_GUARD",
        "PERRY_FACTS_WIDE_RUNGS",
        "PERRY_INT_RANGE_EXACT",
        "PERRY_SHIFT_COUNT_MASK",
    ] {
        assert!(
            COMPILE_ENV_VARS.contains(&name),
            "{name} must key the compile caches"
        );
    }
}

/// The direct Number call switch decides whether a consumer of `f(a)` takes
/// the proven-Number lowering, so `=0` must never reuse an `=1` object.
#[test]
fn direct_number_calls_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_DIRECT_NUMBER_CALLS"),
        "PERRY_FACTS_DIRECT_NUMBER_CALLS must key the compile caches"
    );
}

/// The at-rest default read's switch decides how `a[k] ?? <int32>` is
/// lowered, so `=0` must never reuse an `=1` object.
#[test]
fn rest_default_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_REST_DEFAULT"),
        "PERRY_REST_DEFAULT must key the compile caches"
    );
}

/// N4: the cold-path switch changes helper declarations, call-site
/// attributes and branch weights, so `=0` must never reuse an `=1` object.
#[test]
fn cold_path_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_COLD_PATHS"),
        "PERRY_COLD_PATHS must key the compile caches"
    );
}

/// N12: the switch decides which stack checks a body keeps, so `=0` must
/// never reuse an object built with it on.
#[test]
fn prologue_cost_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_PROLOGUE_COST"),
        "PERRY_PROLOGUE_COST must key the compile caches"
    );
}

/// Value records: the switch changes the facts (and, from
/// VR-3, emitted code), so `=1` must never reuse an object built without it.
#[test]
fn value_records_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_VALUE_RECORDS"),
        "PERRY_FACTS_VALUE_RECORDS must key the compile caches"
    );
}

/// The pure-argument switch decides whether the inliner substitutes a
/// written local for a parameter (and so whether a call in a loop condition
/// is inlined at all), so `=0` must never reuse an `=1` object.
#[test]
fn inline_pure_args_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_INLINE_PURE_ARGS"),
        "PERRY_INLINE_PURE_ARGS must key the compile caches"
    );
}

/// The small-string switch decides how a string `+`, a one-digit
/// `String(n)` and a `charAt` operand are lowered, so `=0` must never reuse
/// an `=1` object.
#[test]
fn small_strings_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_SMALL_STRINGS"),
        "PERRY_SMALL_STRINGS must key the compile caches"
    );
}

/// The call-kinds switch decides whether the facts export a call's result
/// kinds, and so how a `+` of two calls is lowered: `=0` must never reuse an
/// `=1` object.
#[test]
fn call_kinds_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_CALL_KINDS"),
        "PERRY_FACTS_CALL_KINDS must key the compile caches"
    );
}

/// The Array method tiers: the switch changes the facts' model of
/// `Expr::ArrayPop` and the guard, predicate and `pop` entry of every Array
/// method site, so `=0` must never reuse an `=1` object.
#[test]
fn array_method_tiers_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_ARRAY_METHOD_TIERS"),
        "PERRY_ARRAY_METHOD_TIERS must key the compile caches"
    );
}

/// The push method tiers: the switch changes the facts' model of the native
/// array push and the code of every push tier that resolves `push` on its
/// receiver, so `=0` must never reuse an `=1` object.
#[test]
fn push_method_tiers_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_PUSH_METHOD_TIERS"),
        "PERRY_PUSH_METHOD_TIERS must key the compile caches"
    );
}

/// Declared getter results on locked realm holders: the switch changes what
/// a load of such an accessor (a RegExp's `flags`) holds (unknown when off),
/// so `=0` must never reuse an `=1` object.
#[test]
fn declared_getter_results_switch_is_a_cache_input() {
    assert!(
        COMPILE_ENV_VARS.contains(&"PERRY_FACTS_DECLARED_GETTER_RESULTS"),
        "PERRY_FACTS_DECLARED_GETTER_RESULTS must key the compile caches"
    );
}
