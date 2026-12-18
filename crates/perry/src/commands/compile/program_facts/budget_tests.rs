use super::*;

#[test]
fn budget_value_is_a_count_or_unlimited() {
    assert_eq!(parse_budget("unlimited"), Some(0));
    assert_eq!(parse_budget("Unlimited"), Some(0));
    assert_eq!(parse_budget("1000000000"), Some(1_000_000_000));
    assert_eq!(parse_budget("4e9"), Some(4_000_000_000));
    assert_eq!(parse_budget("0"), Some(0));
    assert_eq!(parse_budget("lots"), None);
    assert_eq!(parse_budget("-1"), None);
}

/// Until the production default is decided (owner 2026-12-18), a plain
/// compile has no budget: it behaves as before production mode.
#[test]
fn default_budget_is_none() {
    assert_eq!(DEFAULT_WORK_BUDGET, 0);
}

#[test]
fn counts_print_with_separators() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1000), "1,000");
    assert_eq!(grouped(1_000_000_000), "1,000,000,000");
    assert_eq!(grouped(12_345_678), "12,345,678");
}

/// The production stop's message (owner 2026-12-17): what happened, that the
/// program runs correctly but slower, how to raise the limit and how far the
/// analysis got, in plain words.
#[test]
fn budget_warning_says_what_happened_in_plain_words() {
    let m = budget_warning(1_000_000_000, 1_000_000_123, 190.4, false);
    for want in [
        "stopped the whole-program analysis",
        "1,000,000,123 units of work in 190 s",
        "without whole-program optimization",
        "runs correctly, but slower",
        "--facts-budget",
        "unlimited",
        "PERRY_FACTS_MAX_WORK",
    ] {
        assert!(m.contains(want), "{want:?} missing in\n{m}");
    }
    for jargon in ["fixpoint", "points-to", "wpfacts", "solve", "⊤", "token"] {
        assert!(!m.contains(jargon), "jargon {jargon:?} in\n{m}");
    }
    let p = budget_warning(1_000_000_000, 5, 1.0, true);
    assert!(p.contains("PERRY_FACTS_MAX_PTS"), "{p}");
}
