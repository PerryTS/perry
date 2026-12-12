//! `perry.dynamicCode.exclude`: runtime subsystems a program with dynamic-code
//! sites (`new Function` / `eval` with a run-time body) leaves out.
//!
//! A deferred dynamic-code site means the program may build functions from
//! strings the feature scan never saw, so the feature selection links every
//! subsystem such source could name (`Intl`, `Temporal`, `process.report`, ...).
//! A host that knows what its generated code does (ajv and fast-json-stringify
//! emit only plain JSON/Math/RegExp/Date code) names the subsystems it does not
//! need here. The default is unchanged: nothing is excluded.

use std::collections::BTreeSet;

use anyhow::Result;

/// A subsystem the host may leave out of a program that reaches it only
/// through dynamic code (or a `globalThis` value used by a run-time key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DynamicGroup {
    Intl,
    Temporal,
    Diagnostics,
    Ipc,
    Http2,
    NodeTest,
    Url,
}

impl DynamicGroup {
    pub(crate) const ALL: [DynamicGroup; 7] = [
        DynamicGroup::Intl,
        DynamicGroup::Temporal,
        DynamicGroup::Diagnostics,
        DynamicGroup::Ipc,
        DynamicGroup::Http2,
        DynamicGroup::NodeTest,
        DynamicGroup::Url,
    ];

    /// The name used in `perry.dynamicCode.exclude`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            DynamicGroup::Intl => "intl",
            DynamicGroup::Temporal => "temporal",
            DynamicGroup::Diagnostics => "diagnostics",
            DynamicGroup::Ipc => "ipc",
            DynamicGroup::Http2 => "http2",
            DynamicGroup::NodeTest => "node-test",
            DynamicGroup::Url => "url",
        }
    }

    /// The perry-runtime features the group stands for.
    pub(crate) const fn runtime_features(self) -> &'static [&'static str] {
        match self {
            DynamicGroup::Intl => &["intl-namespace", "intl-locale"],
            DynamicGroup::Temporal => &["temporal"],
            DynamicGroup::Diagnostics => &["diagnostics"],
            DynamicGroup::Ipc => &["proc-ipc"],
            DynamicGroup::Http2 => &["mod-http2-constants"],
            DynamicGroup::NodeTest => &["mod-node-test"],
            DynamicGroup::Url => &["url-engine"],
        }
    }

    /// Whether `process.getBuiltinModule(<run-time string>)` can reach the
    /// subsystem. `Intl` is a global, not a module, so it cannot.
    pub(crate) const fn reached_by_builtin_modules(self) -> bool {
        !matches!(self, DynamicGroup::Intl)
    }

    /// Whether a `globalThis` value used by a run-time key can reach the
    /// subsystem (it can reach the globals and `process`, not the Node modules).
    pub(crate) const fn reached_by_global_escape(self) -> bool {
        matches!(
            self,
            DynamicGroup::Intl
                | DynamicGroup::Temporal
                | DynamicGroup::Diagnostics
                | DynamicGroup::Url
                | DynamicGroup::Ipc
        )
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.name() == name)
    }
}

/// Subsystems that dynamic code always needs (the interpreter itself and the
/// engines the generated code of the schema-codegen ecosystem leans on).
const NOT_EXCLUDABLE: &[&str] = &[
    "dyn-eval",
    "regex",
    "regex-unicode",
    "json",
    "math",
    "reflect",
    "atomics",
    "bigint",
    "typedarray",
];

fn valid_names() -> String {
    DynamicGroup::ALL
        .iter()
        .map(|group| group.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parse the `perry.dynamicCode` value of the host package.json.
pub(crate) fn parse_config(value: &serde_json::Value) -> Result<BTreeSet<DynamicGroup>> {
    let config = value.as_object().ok_or_else(|| {
        anyhow::anyhow!("`perry.dynamicCode` must be an object: {{\"exclude\": [<group>, ...]}}")
    })?;
    if let Some(key) = config.keys().find(|key| key.as_str() != "exclude") {
        anyhow::bail!(
            "`perry.dynamicCode.{key}` is not an option; `perry.dynamicCode` accepts only `exclude`"
        );
    }
    let Some(exclude) = config.get("exclude") else {
        return Ok(BTreeSet::new());
    };
    let entries = exclude.as_array().ok_or_else(|| {
        anyhow::anyhow!(
            "`perry.dynamicCode.exclude` must be an array of group names ({})",
            valid_names()
        )
    })?;
    let mut groups = BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let name = entry.as_str().ok_or_else(|| {
            anyhow::anyhow!(
                "`perry.dynamicCode.exclude[{index}]` must be a group name string ({})",
                valid_names()
            )
        })?;
        match DynamicGroup::from_name(name) {
            Some(group) => {
                groups.insert(group);
            }
            None if NOT_EXCLUDABLE.contains(&name) => anyhow::bail!(
                "`perry.dynamicCode.exclude` cannot exclude `{name}`: dynamic code needs it. Excludable groups: {}",
                valid_names()
            ),
            None => anyhow::bail!(
                "`perry.dynamicCode.exclude` has unknown group `{name}`. Valid groups: {}",
                valid_names()
            ),
        }
    }
    Ok(groups)
}

pub(crate) fn describe(groups: &BTreeSet<DynamicGroup>) -> String {
    groups
        .iter()
        .map(|group| group.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `-v`: the excluded groups the link still carries, because something other
/// than a run-time string selects them: a static use, a native addon that can
/// reach the whole runtime, or (for `diagnostics`) a GC diagnostics variable
/// set while compiling. `selected` is the `perry-runtime/<feature>` list the
/// feature selection produced.
pub(crate) fn report_still_linked(excluded: &BTreeSet<DynamicGroup>, selected: &[String]) {
    let kept: BTreeSet<DynamicGroup> = excluded
        .iter()
        .copied()
        .filter(|group| {
            group.runtime_features().iter().any(|feature| {
                selected
                    .iter()
                    .any(|f| f.strip_prefix("perry-runtime/") == Some(feature))
            })
        })
        .collect();
    if !kept.is_empty() {
        eprintln!(
            "  Dynamic code: excluded but still linked (static use, native addon or GC diagnostics variable): {}",
            describe(&kept)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: serde_json::Value) -> Result<BTreeSet<DynamicGroup>> {
        parse_config(&value)
    }

    #[test]
    fn exclude_names_map_to_groups() {
        let groups = parse(json!({"exclude": ["intl", "temporal", "node-test", "url", "ipc"]}))
            .expect("valid config");
        assert_eq!(
            groups.into_iter().collect::<Vec<_>>(),
            [
                DynamicGroup::Intl,
                DynamicGroup::Temporal,
                DynamicGroup::Ipc,
                DynamicGroup::NodeTest,
                DynamicGroup::Url
            ]
        );
        assert!(parse(json!({})).expect("empty").is_empty());
        assert!(parse(json!({"exclude": []})).expect("empty").is_empty());
    }

    #[test]
    fn malformed_config_is_an_error_naming_the_valid_groups() {
        for bad in [
            json!({"exclude": "intl"}),
            json!({"exclude": [1]}),
            json!({"exclude": ["Intl"]}),
            json!({"exclude": ["icu"]}),
        ] {
            let message = parse(bad.clone()).expect_err(&bad.to_string()).to_string();
            assert!(
                message.contains("intl, temporal, diagnostics, ipc, http2, node-test, url"),
                "{bad}: {message}"
            );
        }
        for bad in [json!(["intl"]), json!({"include": ["intl"]})] {
            parse(bad.clone()).expect_err(&bad.to_string());
        }
    }

    #[test]
    fn required_subsystems_are_not_excludable() {
        for name in ["regex-unicode", "json", "math", "dyn-eval"] {
            let message = parse(json!({"exclude": [name]}))
                .expect_err(name)
                .to_string();
            assert!(message.contains("cannot exclude"), "{name}: {message}");
        }
    }
}
