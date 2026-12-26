//! `--output-type` accepts the five values Perry knows and no other.

use super::CompileArgs;
use clap::Parser;

#[derive(Parser)]
struct TestCli {
    #[command(flatten)]
    args: CompileArgs,
}

fn parse(flags: &[&str]) -> Result<CompileArgs, clap::Error> {
    TestCli::try_parse_from(["perry", "app.ts"].iter().chain(flags)).map(|cli| cli.args)
}

const KNOWN: [&str; 5] = ["executable", "dylib", "staticlib", "cdylib", "cstaticlib"];

#[test]
fn every_known_output_type_is_accepted() {
    for known in KNOWN {
        let args = parse(&["--output-type", known]).unwrap_or_else(|e| panic!("{known}: {e}"));
        assert_eq!(args.output_type, known);
    }
}

#[test]
fn the_output_type_is_an_executable_when_none_is_given() {
    assert_eq!(parse(&[]).unwrap().output_type, "executable");
}

#[test]
fn an_unknown_output_type_is_an_error_that_lists_the_known_ones() {
    for unknown in [
        "nonsense",
        "exe",
        "bin",
        "lib",
        "",
        "Executable",
        "DYLIB",
        "dylib ",
        "static-lib",
        "cdylibs",
    ] {
        let error = match parse(&["--output-type", unknown]) {
            Ok(args) => panic!("{unknown:?} was accepted as {:?}", args.output_type),
            Err(error) => error,
        };
        assert_eq!(error.kind(), clap::error::ErrorKind::InvalidValue);
        let message = error.to_string();
        // An empty value has nothing to name.
        if !unknown.is_empty() {
            assert!(message.contains(&format!("'{unknown}'")), "{message}");
        }
        assert!(message.contains("--output-type"), "{message}");
        for known in KNOWN {
            assert!(message.contains(known), "{known} is not listed:\n{message}");
        }
    }
}
