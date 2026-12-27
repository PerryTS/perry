//! Method calls on typed arrays the realm makes (R-TA-MEMBER).
use super::*;

fn solve(src: &str, cfg: FactsConfig) -> ProgramFacts {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            ..cfg
        },
    );
    assert!(!pf.stats.aborted, "{src}");
    pf
}

fn sabotaged(c: &str) -> FactsConfig {
    FactsConfig {
        sabotage: Some(c.to_string()),
        ..FactsConfig::default()
    }
}

/// `map` and `filter` of a Buffer make a Buffer, whose `subarray`, `slice`
/// and `fill` are `Buffer.prototype`'s; `with`, `toSorted` and `toReversed`
/// make a Uint8Array, as every method of another kind does. (The species of a
/// Buffer is an unknown constructor: its results are beside the Buffer.)
#[test]
fn a_buffer_maps_and_filters_to_a_buffer() {
    // May the receiver of the last call be a Buffer?
    let made = |recv: &str, m: &str, cfg| {
        let s = format!(
            "function main() {{ const b: any = {recv}; return b.{m}.fill(0); }}\nconsole.log(main());"
        );
        let text = solve(&s, cfg).dump_text();
        let line = text
            .lines()
            .find(|l| l.starts_with("S ") && l.contains(" .fill call=1"));
        let line = line.unwrap_or_else(|| panic!("no call: {s}"));
        line.contains("obj:Buffer@")
    };
    for m in ["map((x: number) => x)", "filter((x: number) => x > 1)"] {
        let buffer = "Buffer.from([1, 2])";
        assert!(made(buffer, m, FactsConfig::default()), "{m}");
        assert!(!made(buffer, m, sabotaged("tamember:1b")), "{m}");
        assert!(!made("new Int8Array(2)", m, FactsConfig::default()), "{m}");
    }
    for m in ["with(0, 1)", "toSorted()", "toReversed()"] {
        let of = made("Buffer.from([1, 2])", m, FactsConfig::default());
        assert!(!of, "{m}");
    }
}
