//! Output policy for compiler/toolchain subprocesses spawned by `perry compile`.
//!
//! Successful Cargo, rustc, clang, Swift, and linker output describes Perry's
//! implementation rather than the user's TypeScript. Keep it out of the
//! default UI, while retaining the stream for `--verbose` and replaying it when
//! the tool fails and it becomes actionable.

use std::collections::HashMap;
use std::io::{self, Write};
use std::process::{Command, ExitStatus};

pub(crate) fn run_internal_tool(cmd: &mut Command, verbose: u8) -> io::Result<ExitStatus> {
    if verbose > 0 {
        return cmd.status();
    }
    run_internal_tool_with_errors(cmd, verbose).map(|(status, _)| status)
}

/// [`run_internal_tool`], and what the tool wrote to its error stream, for a
/// caller that can say more about a failure. `-v` prints it with each repeated
/// warning once; empty under `-vv`, where the stream goes to the terminal as
/// it comes.
pub(crate) fn run_internal_tool_with_errors(
    cmd: &mut Command,
    verbose: u8,
) -> io::Result<(ExitStatus, String)> {
    if verbose > 1 {
        return cmd.status().map(|status| (status, String::new()));
    }

    let output = cmd.output()?;
    if verbose > 0 {
        let _ = io::stdout().write_all(&output.stdout);
        let _ = io::stdout().flush();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        eprint!("{}", warnings_once(&errors));
        return Ok((output.status, errors));
    }
    if !output.status.success() {
        // Preserve the child's stdout/stderr split and make the actual compiler
        // error visible before the higher-level Perry context is printed.
        let _ = io::stdout().write_all(&output.stdout);
        let _ = io::stdout().flush();
        let _ = io::stderr().write_all(&output.stderr);
        let _ = io::stderr().flush();
    }
    let mut errors = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        // MSVC's link.exe reports its errors on stdout.
        errors.push_str(&String::from_utf8_lossy(&output.stdout));
    }
    Ok((output.status, errors))
}

/// The linker warns once per archive member: `ld: warning: object file
/// (lib.a[7](x.o)) was built for ...`. Warnings that differ only in what is in
/// parentheses are one.
fn warnings_once(errors: &str) -> String {
    let mut lines: Vec<(&str, usize)> = Vec::new();
    let mut known = HashMap::new();
    for line in errors.lines() {
        if line.contains("warning: ") {
            let first = *known
                .entry(outside_parentheses(line))
                .or_insert(lines.len());
            if let Some((_, more)) = lines.get_mut(first) {
                *more += 1;
                continue;
            }
        }
        lines.push((line, 0));
    }
    lines
        .into_iter()
        .map(|(line, more)| match more {
            0 => format!("{line}\n"),
            1 => format!("{line} (and 1 more place)\n"),
            more => format!("{line} (and {more} more places)\n"),
        })
        .collect()
}

fn outside_parentheses(line: &str) -> String {
    let mut depth = 0usize;
    line.chars()
        .filter(|c| {
            depth += usize::from(*c == '(');
            let outside = depth == 0;
            depth = depth.saturating_sub(usize::from(*c == ')'));
            outside
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::warnings_once;

    #[test]
    fn a_linker_warning_of_many_objects_is_one_line() {
        let newer = |object: &str| {
            format!(
                "ld: warning: object file (/a/lib.a[7]({object})) was built for newer 'macOS' version (27.3)\n"
            )
        };
        let errors = [
            &newer("a.o"),
            "ld: note\n",
            &newer("b.o"),
            &newer("c.o"),
            "ld: note\n",
        ];
        let first = newer("a.o");
        assert_eq!(
            warnings_once(&errors.concat()),
            format!(
                "{} (and 2 more places)\nld: note\nld: note\n",
                first.trim_end()
            )
        );
    }
}
