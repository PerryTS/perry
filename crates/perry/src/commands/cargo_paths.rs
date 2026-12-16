//! Keep rustc's source locations useful without embedding the builder's home.
use std::process::Command;

const ENCODED: &str = "CARGO_ENCODED_RUSTFLAGS";
const PLAIN: &str = "RUSTFLAGS";

pub(super) fn remap_paths(cmd: &mut Command, triple: Option<&str>) {
    let triple = triple.unwrap_or(super::compile::target_packages::HOST_TRIPLE);
    let target = format!(
        "CARGO_TARGET_{}_RUSTFLAGS",
        triple.to_uppercase().replace('-', "_")
    );
    // Global flags shadow Cargo's target flags, including Perry's Android
    // page size and TLS options and the HarmonyOS linker arguments.
    let extra = cmd.get_envs().filter_map(|(key, value)| {
        (key == PLAIN || key == target.as_str()).then_some(value?.to_str()?)
    });
    let flags = remapped_flags(|key| std::env::var(key).ok(), &target, extra);
    if let Some((key, value)) = flags {
        cmd.env(key, value);
    }
}

fn remapped_flags<'a>(
    env: impl Fn(&str) -> Option<String>,
    target: &str,
    extra: impl Iterator<Item = &'a str>,
) -> Option<(&'static str, String)> {
    let mut roots = Vec::new();
    for key in ["HOME", "USERPROFILE", "CARGO_HOME", "RUSTUP_HOME"] {
        if let Some(root) = env(key).filter(|v| !v.is_empty() && !roots.contains(v)) {
            roots.push(root);
        }
    }
    let mut args: Vec<_> = extra
        .flat_map(|flags| flags.split(' '))
        .filter(|arg| !arg.is_empty())
        .map(str::to_owned)
        .collect();
    if roots.is_empty() && args.is_empty() {
        return None;
    }
    // Cargo splits RUSTFLAGS on spaces, with no quoting or escaping.
    let encoded = env(ENCODED);
    let use_encoded = encoded.is_some() || roots.iter().any(|root| root.contains(' '));
    let (key, sep) = if use_encoded {
        (ENCODED, "\x1f")
    } else {
        (PLAIN, " ")
    };
    let mut flags = encoded.unwrap_or_else(|| {
        let plain = env(PLAIN).or_else(|| env(target)).unwrap_or_default();
        if use_encoded {
            plain
                .split(' ')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(sep)
        } else {
            plain
        }
    });
    args.extend(
        roots
            .into_iter()
            .map(|root| format!("--remap-path-prefix={root}=~")),
    );
    if !flags.is_empty() {
        flags.push_str(sep);
    }
    flags.push_str(&args.join(sep));
    Some((key, flags))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(vars: &[(&str, &str)], extra: &[&str]) -> Option<(&'static str, String)> {
        remapped_flags(
            |name| {
                vars.iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.to_string())
            },
            "CARGO_TARGET_TEST_RUSTFLAGS",
            extra.iter().copied(),
        )
    }

    #[test]
    fn appends_distinct_nonempty_roots() {
        let env = [
            (PLAIN, "-C opt-level=1"),
            ("HOME", "/home/me"),
            ("CARGO_HOME", "/packages"),
            ("RUSTUP_HOME", "/tools"),
        ];
        let expected = "-C opt-level=1 --remap-path-prefix=/home/me=~ \
                        --remap-path-prefix=/packages=~ --remap-path-prefix=/tools=~";
        assert_eq!(flags(&env, &[]), Some((PLAIN, expected.into())));
        assert_eq!(
            flags(
                &[
                    ("HOME", "/root"),
                    ("CARGO_HOME", "/root"),
                    ("RUSTUP_HOME", "")
                ],
                &[]
            ),
            Some((PLAIN, "--remap-path-prefix=/root=~".into()))
        );
        assert_eq!(flags(&[], &[]), None);
    }

    #[test]
    fn encoded_flags_take_precedence_and_include_perry_options() {
        let env = [
            (PLAIN, "ignored"),
            (ENCODED, "--cfg\x1fmode=\"a b\""),
            ("HOME", "/root"),
        ];
        let expected = "--cfg\x1fmode=\"a b\"\x1f-Z\x1ftls-model=global-dynamic\x1f--remap-path-prefix=/root=~";
        assert_eq!(
            flags(&env, &["-Z tls-model=global-dynamic"]),
            Some((ENCODED, expected.into()))
        );
        assert_eq!(
            flags(&[(ENCODED, ""), ("CARGO_HOME", "/cargo")], &[]),
            Some((ENCODED, "--remap-path-prefix=/cargo=~".into()))
        );
    }

    #[test]
    fn spaces_in_windows_home_stay_in_one_argument() {
        assert_eq!(
            flags(
                &[
                    ("USERPROFILE", r"C:\Users\A B"),
                    ("CARGO_TARGET_TEST_RUSTFLAGS", "-C opt-level=2")
                ],
                &[]
            ),
            Some((
                ENCODED,
                "-C\x1fopt-level=2\x1f--remap-path-prefix=C:\\Users\\A B=~".into()
            ))
        );
    }
}
