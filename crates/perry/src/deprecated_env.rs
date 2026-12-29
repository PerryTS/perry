//! Variables that an option of `perry compile` replaces. A variable here still
//! works and `warn` says that the next version ignores it.

use clap::ArgMatches;
use clap::parser::ValueSource;

/// The variable, the option as the user types it, and the clap id of the
/// argument that makes the variable irrelevant.
const REPLACED: &[(&str, &str, &str)] = &[
    ("PERRY_PROGRAM_FACTS", "--facts off", "facts"),
    (
        "PERRY_FACTS_STOP_AT_UNKNOWN",
        "--facts dev --facts-stop-at",
        "facts_stop_at",
    ),
    (
        "PERRY_FACTS_UNKNOWN_SEEDS",
        "--facts dev --facts-list-unknown",
        "facts_list_unknown",
    ),
    ("PERRY_SOURCE_ROOT", "--source-root", "source_root"),
    (
        "PERRY_SOURCE_ROOT_TARGET",
        "--source-root-target",
        "source_root_target",
    ),
    (
        "PERRY_FUNCTION_SOURCE",
        "--function-source",
        "function_source",
    ),
    ("PERRY_FP_CONTRACT", "--fp-contract", "fp_contract"),
    ("PERRY_FAST_MATH", "--fast-math", "fast_math"),
    ("PERRY_DEBUG_SYMBOLS", "--debug-symbols", "debug_symbols"),
    ("PERRY_OPT_REPORT", "--opt-report", "opt_report"),
    ("PERRY_SKIP_CODEGEN", "--no-codegen", "no_codegen"),
    (
        "PERRY_ALLOW_COMPUTED_PROTO_WRITES",
        "--allow-computed-proto-writes",
        "allow_computed_proto_writes",
    ),
    (
        "PERRY_ALLOW_COMPUTED_BUILTIN_WRITES",
        "--allow-computed-builtin-writes",
        "allow_computed_builtin_writes",
    ),
    ("PERRY_EMIT_ATTEST", "--emit-attest", "emit_attest"),
    ("PERRY_EMIT_SANDBOX", "--emit-sandbox", "emit_sandbox"),
];

/// Prints one line for each variable the user has set without its option. It
/// must run before Perry sets any of them for its own use; the marker tells a
/// child `perry`, which inherits those, to stay silent.
pub(crate) fn warn(matches: &ArgMatches, quiet: bool) {
    let Some((command @ ("compile" | "run" | "dev"), args)) = matches.subcommand() else {
        return;
    };
    if !quiet && std::env::var_os("PERRY_DEPRECATED_ENV_TOLD").is_none() {
        for line in lines(command, args, |name| std::env::var_os(name).is_some()) {
            eprintln!("{line}");
        }
    }
    // SAFETY: Perry has started no thread that reads the environment yet.
    unsafe { std::env::set_var("PERRY_DEPRECATED_ENV_TOLD", "1") };
}

fn lines(command: &str, args: &ArgMatches, is_set: impl Fn(&str) -> bool) -> Vec<String> {
    // `run` and `dev` lack these arguments, and clap panics on an unknown id.
    let given =
        |id: &str| command == "compile" && args.value_source(id) == Some(ValueSource::CommandLine);
    REPLACED
        .iter()
        .filter(|(name, _, id)| is_set(name) && !given(id))
        .map(|(name, option, _)| {
            format!(
                "Warning: {name} is deprecated and the next version of Perry ignores it; \
                 use `perry compile {option}`."
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn told(argv: &[&str], set: &[&str]) -> Vec<String> {
        let matches = crate::Cli::command().get_matches_from(argv);
        let (command, args) = matches.subcommand().unwrap();
        lines(command, args, |name| set.contains(&name))
    }

    #[test]
    fn each_row_names_an_option_of_compile() {
        let cli = crate::Cli::command();
        let compile = cli.find_subcommand("compile").unwrap();
        for (name, option, id) in REPLACED {
            let arg = compile
                .get_arguments()
                .find(|arg| arg.get_id() == id)
                .unwrap_or_else(|| panic!("{name}: `perry compile` has no argument {id}"));
            let long = format!("--{}", arg.get_long().unwrap());
            assert!(option.split(' ').any(|word| word == long), "{name}");
        }
    }

    #[test]
    fn a_variable_warns_once_unless_its_option_is_given() {
        let compile = ["perry", "compile", "a.ts"];
        assert!(told(&compile, &[]).is_empty());
        for argv in [&compile[..], &["perry", "run", "a.ts"]] {
            let lines = told(argv, &["PERRY_FAST_MATH"]);
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert!(lines[0].contains("PERRY_FAST_MATH is deprecated"));
            assert!(lines[0].contains("`perry compile --fast-math`"));
        }
        let with_option = ["perry", "compile", "a.ts", "--fast-math"];
        assert!(told(&with_option, &["PERRY_FAST_MATH"]).is_empty());
        assert_eq!(told(&with_option, &["PERRY_OPT_REPORT"]).len(), 1);
    }
}
