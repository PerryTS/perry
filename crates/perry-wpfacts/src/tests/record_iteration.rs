use super::*;

fn receivers(src: &str) -> String {
    let pf = facts(src);
    let at = pf.sites.iter().find(|s| s.key == "testResult").unwrap();
    format!("{:?}", at.receivers)
}

#[test]
fn record_fields_are_not_iterator_values() {
    let r = receivers(
        r#"
        class Field { testResult = 1 }
        const rec: any = JSON.parse('{}');
        rec.payload = new Field();
        for (const v of rec) console.log(v.testResult);
    "#,
    );
    assert!(!r.contains("Field"), "{r}");
}

#[test]
fn record_iteration_uses_the_installed_iterator() {
    let r = receivers(
        r#"
        class Yielded { testResult = 2 }
        const rec: any = JSON.parse('{}');
        rec[Symbol.iterator] = () => ({ next: () => ({ done: false, value: new Yielded() }) });
        for (const v of rec) console.log(v.testResult);
    "#,
    );
    assert!(r.contains("Yielded"), "{r}");
}

#[test]
fn array_from_keeps_indexed_reads_of_array_like_records() {
    let r = receivers(
        r#"
        class Indexed { testResult = 3 }
        const rec: any = JSON.parse('{}');
        class Named { testResult = 1 }
        rec.label = new Named();
        rec.length = 1;
        rec[0] = new Indexed();
        console.log(Array.from(rec)[0].testResult);
    "#,
    );
    assert!(r.contains("Indexed") && !r.contains("Named"), "{r}");
}

#[test]
fn array_iteration_distinguishes_named_and_indexed_stores() {
    let r = receivers(
        r#"
        class Named { testResult = 1 }
        class Indexed { testResult = 2 }
        const a: any = [];
        a.label = new Named();
        a[1] = new Indexed();
        for (const v of a) console.log(v.testResult);
    "#,
    );
    assert!(r.contains("Indexed") && !r.contains("Named"), "{r}");
}
