/// Everything lowered after an abrupt operand's `unreachable` is dead code
/// (#11450): the continuation of the inlined constructor
/// (`ctor.return.after*`) exists and no path from the entry of `function`
/// reaches it. Its predecessors do not matter: later passes put blocks of
/// their own before it, and those are dead too.
pub fn assert_code_after_abrupt_operand_is_dead(function: &str) {
    let (mut entry, mut throwing) = (None, None);
    let mut blocks: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    let mut current = "";
    for line in function.lines() {
        if let Some(label) = line.strip_suffix(':').filter(|l| !l.starts_with(' ')) {
            current = label;
            entry.get_or_insert(label);
        }
        // The dead code has a throw of its own; the first one is the operand's.
        if line.contains("@js_throw_reference_error_this_before_super") {
            throwing.get_or_insert(current);
        }
        blocks.entry(current).or_default().push(line);
    }
    let mut reached = std::collections::HashSet::new();
    let mut pending = vec![entry.expect("the function has an entry block")];
    while let Some(label) = pending.pop() {
        if !reached.insert(label) {
            continue;
        }
        for line in &blocks[label] {
            pending.extend(
                line.split("label %")
                    .skip(1)
                    .map(|rest| rest.split([',', ' ', ']', '\n']).next().unwrap()),
            );
        }
    }
    let throwing = throwing.expect("the abrupt operand emits its runtime throw");
    assert!(
        reached.contains(throwing),
        "the throw itself must be reachable:\n{function}"
    );
    assert_eq!(
        blocks[throwing].iter().rev().find(|l| !l.trim().is_empty()),
        Some(&"  unreachable"),
        "the throw's own block must terminate in `unreachable`:\n{function}"
    );
    let continuations: Vec<_> = blocks
        .keys()
        .filter(|l| l.starts_with("ctor.return.after"))
        .collect();
    assert!(
        !continuations.is_empty(),
        "no continuation block after the throw:\n{function}"
    );
    for label in continuations {
        assert!(
            !reached.contains(label),
            "`{label}` after the throw must be dead:\n{function}"
        );
    }
}
