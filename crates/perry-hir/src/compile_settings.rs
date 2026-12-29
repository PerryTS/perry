//! Options of the running `perry compile` that the lowering, the analysis,
//! codegen and the link read far from the command line. The driver sets them
//! before the workers start and again for every compile of `perry dev`.

use std::sync::RwLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub debug_symbols: bool,
    /// `--opt-report` or `--emit-types`: codegen records what it could not prove.
    pub opt_report: bool,
    pub function_source_header: bool,
    /// `--facts off`.
    pub no_program_facts: bool,
    pub allow_computed_proto_writes: bool,
    pub allow_computed_builtin_writes: bool,
    /// As `package.json` and the options give it together.
    pub fast_math: bool,
    /// The mode of `--fp-contract`, once it is known.
    pub fp_contract: Option<&'static str>,
    /// `--facts dev --facts-stop-at`: the number of the seed; 0 does not stop.
    pub facts_stop_at: u64,
    pub facts_list_unknown: bool,
}

impl Settings {
    /// The settings that change the compiled program, as text for the cache
    /// keys. The others only print or stop, and the arithmetic has fields of
    /// its own in the object key.
    pub fn cache_key(&self) -> String {
        let Settings {
            debug_symbols,
            function_source_header,
            no_program_facts,
            allow_computed_proto_writes,
            allow_computed_builtin_writes,
            fast_math: _,
            fp_contract: _,
            opt_report: _,
            facts_stop_at: _,
            facts_list_unknown: _,
        } = *self;
        [
            debug_symbols,
            function_source_header,
            no_program_facts,
            allow_computed_proto_writes,
            allow_computed_builtin_writes,
        ]
        .map(|on| if on { '1' } else { '0' })
        .iter()
        .collect()
    }

    /// The analysis prints what it cannot know, so it has to run.
    pub fn lists_unknown_values(&self) -> bool {
        self.facts_stop_at != 0 || self.facts_list_unknown
    }
}

static CURRENT: RwLock<Option<Settings>> = RwLock::new(None);

pub fn get() -> Settings {
    CURRENT.read().unwrap().unwrap_or_default()
}

pub fn set(settings: Settings) {
    *CURRENT.write().unwrap() = Some(settings);
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn what_changes_the_program_changes_the_key() {
        let key = |change: fn(&mut Settings)| {
            let mut settings = Settings::default();
            change(&mut settings);
            settings.cache_key()
        };
        let keys = std::collections::BTreeSet::from([
            key(|_| {}),
            key(|s| s.debug_symbols = true),
            key(|s| s.function_source_header = true),
            key(|s| s.no_program_facts = true),
            key(|s| s.allow_computed_proto_writes = true),
            key(|s| s.allow_computed_builtin_writes = true),
        ]);
        assert_eq!(keys.len(), 6, "{keys:?}");
        assert_eq!(key(|_| {}), key(|s| s.opt_report = true));
        assert_eq!(key(|_| {}), key(|s| s.facts_stop_at = 1));
        assert_eq!(key(|_| {}), key(|s| s.facts_list_unknown = true));
    }
}
