//! The help texts as a user sees them: the command groups of `perry -h`, and a
//! `-h` that shows only the common flags of a command.

use clap::Command;

/// The commands in the groups and order `perry -h` prints them.
const GROUPS: &[(&str, &[&str])] = &[
    (
        "Build",
        &["init", "compile", "run", "dev", "target", "cache"],
    ),
    (
        "Check",
        &["check", "doctor", "explain", "audit", "verify", "lock"],
    ),
    (
        "Publish",
        &["setup", "publish", "appstore", "login", "updater"],
    ),
    (
        "Tools",
        &["install", "types", "i18n", "native", "widget", "update"],
    ),
];

/// `perry`'s command line, ready to parse `args`. With `-h`, the flags that
/// have a help heading are left out and a last line names `--help`.
pub fn prepare(cmd: Command, args: &[String]) -> Command {
    let template = root_template(&cmd);
    let cmd = cmd.help_template(template);
    let short = args
        .iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "-h");
    if short {
        common_flags_only(cmd, "perry")
    } else {
        cmd
    }
}

fn root_template(cmd: &Command) -> String {
    let styles = cmd.get_styles();
    let (header, literal) = (styles.get_header(), styles.get_literal());
    let mut commands = String::new();
    for (title, names) in GROUPS {
        commands.push_str(&format!("{header}{title}:{header:#}\n"));
        // A build without some features has fewer commands.
        for sub in names.iter().filter_map(|name| cmd.find_subcommand(name)) {
            let about = sub.get_about().cloned().unwrap_or_default();
            commands.push_str(&format!(
                "  {literal}{:<10}{literal:#}{about}\n",
                sub.get_name()
            ));
        }
        commands.push('\n');
    }
    format!(
        "{{about}}\n\n{{usage-heading}} {{usage}}\n\n{commands}{header}Options:{header:#}\n{{options}}{{after-help}}"
    )
}

fn common_flags_only(cmd: Command, path: &str) -> Command {
    let more = format!("All options: {path} --help");
    let after = match cmd.get_after_help().map(ToString::to_string) {
        // Examples end with an indented line; the pointer is not one of them.
        Some(text) if text.lines().last().is_some_and(|l| l.starts_with(' ')) => {
            format!("{text}\n\n{more}")
        }
        Some(text) => format!("{text}\n{more}"),
        None => more,
    };
    cmd.after_help(after)
        .mut_args(|arg| {
            let rare = arg.get_help_heading().is_some();
            if rare { arg.hide(true) } else { arg }
        })
        .mut_subcommands(|sub| {
            let path = format!("{path} {}", sub.get_name());
            common_flags_only(sub, &path)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    const FLAGS_PAGE: &str = include_str!("../../../../docs/src/cli/flags.md");

    fn visit(cmd: &Command, path: &str, check: &mut dyn FnMut(&Command, &str)) {
        check(cmd, path);
        for sub in cmd.get_subcommands() {
            visit(sub, &format!("{path} {}", sub.get_name()), check);
        }
    }

    /// What is wrong with a help text: it must be one short sentence.
    fn problem(text: &str) -> Option<&'static str> {
        let issue = text
            .match_indices('#')
            .any(|(i, _)| text[i + 1..].starts_with(|c: char| c.is_ascii_digit()));
        if text.is_empty() {
            Some("no help text")
        } else if text.chars().count() > 120 {
            Some("longer than 120 characters")
        } else if text.contains(". ") || text.contains('\n') {
            Some("more than one sentence")
        } else if issue {
            Some("names an issue")
        } else {
            None
        }
    }

    #[test]
    fn every_help_text_is_one_short_sentence() {
        let mut wrong = Vec::new();
        visit(&crate::Cli::command(), "perry", &mut |cmd, path| {
            let about = cmd.get_about().map(ToString::to_string).unwrap_or_default();
            wrong.extend(problem(&about).map(|why| format!("{path}: {why}")));
            assert!(cmd.get_long_about().is_none(), "{path}: two help texts");
            for arg in cmd.get_arguments().filter(|arg| !arg.is_hide_set()) {
                let help = arg.get_help().map(ToString::to_string).unwrap_or_default();
                let why = if arg.get_long_help().is_some() {
                    Some("two help texts")
                } else {
                    problem(&help)
                };
                wrong.extend(why.map(|why| format!("{path} {}: {why}", arg.get_id())));
            }
        });
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(problem("Works around #12"), Some("names an issue"));
    }

    #[test]
    fn short_help_of_compile_fits_a_screen() {
        let args = ["perry", "compile", "-h"].map(String::from);
        let error = prepare(crate::Cli::command(), &args)
            .try_get_matches_from(&args)
            .unwrap_err();
        let help = error.to_string();
        assert_eq!(error.kind(), clap::error::ErrorKind::DisplayHelp);
        assert!(help.lines().count() <= 30, "{help}");
        assert!(help.contains("--target") && !help.contains("--facts"));
        assert!(
            help.trim_end()
                .ends_with("All options: perry compile --help")
        );
    }

    #[test]
    fn every_command_is_in_one_group() {
        for sub in crate::Cli::command().get_subcommands() {
            let groups = GROUPS
                .iter()
                .filter(|(_, names)| names.contains(&sub.get_name()));
            assert_eq!(groups.count(), 1, "{}", sub.get_name());
        }
    }

    #[test]
    fn every_compile_flag_is_in_the_flags_page() {
        let cmd = crate::Cli::command();
        let compile = cmd.find_subcommand("compile").unwrap();
        let missing: Vec<_> = compile
            .get_arguments()
            .chain(cmd.get_arguments())
            .filter(|arg| !arg.is_hide_set())
            .filter_map(|arg| arg.get_long())
            .filter(|long| {
                let name = format!("--{long}");
                !FLAGS_PAGE.match_indices(&name).any(|(i, _)| {
                    !FLAGS_PAGE[i + name.len()..]
                        .starts_with(|c: char| c == '-' || c.is_ascii_alphanumeric())
                })
            })
            .collect();
        assert!(missing.is_empty(), "not in flags.md: {missing:?}");
    }
}
