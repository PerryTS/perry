// #7647 end-to-end gate fixture for the layout-state family: parse, churn, read back.
//
// Driven by scripts/gc/gc_parse_churn_layout_gate.sh.
//
// SHAPE. `RECORDS` JSON records with two string fields each. Values are unique per record and
// field, so a corrupted slot is detected, and longer than 5 characters, so they are heap strings
// and not inline values. The text is a top-level array in the size window `js_json_parse` routes
// to the lazy tape by default; the gate runs with `PERRY_JSON_TAPE=0`, so every record is built
// before the churn starts.
//
// Each string is reachable only through its record's field. A record whose layout state says it
// holds no references loses the string at a collection.
//
// This file asserts byte-exact field values after the churn: `MISMATCHES` must be 0.

const RECORDS = 4000;

function fieldA(i: number): string {
    return "layout-state-alpha-" + String(i);
}
function fieldB(i: number): string {
    return "layout-state-bravo-" + String(i);
}

function buildBlob(n: number): string {
    const parts: string[] = ["["];
    for (let i = 0; i < n; i++) {
        if (i > 0) parts.push(",");
        parts.push('{"a":"' + fieldA(i) + '","b":"' + fieldB(i) + '"}');
    }
    parts.push("]");
    return parts.join("");
}

// Parse behind a function boundary so the (potentially large) JSON source
// text is a function-local, not a module-level global. Module-level
// `const`s are registered GC roots for the whole process lifetime (see
// CLAUDE.md's NaN-Boxing section); a function-local's shadow-stack root is
// popped when the function returns, so the source text is ordinary garbage
// by the time the churn loop below runs -- matching how a real "parse once,
// work with the tree" caller is shaped, and keeping the subject of this
// probe to exactly the record cohort the churn should threaten.
function parseRecords(n: number): { a: string; b: string }[] {
    const blob = buildBlob(n);
    console.log("BLOB_BYTES", blob.length);
    return JSON.parse(blob) as { a: string; b: string }[];
}

const records = parseRecords(RECORDS);
console.log("PARSED_LENGTH", records.length);

// Heap churn: enough discarded allocation, across enough separate rounds, to
// force several nursery collections (each round's `garbage` array goes dead
// as soon as the next round starts). Nothing here references `records` --
// see the shape note above.
const CHURN_ROUNDS = 600;
const CHURN_PER_ROUND = 400;
let churnTouch = 0;
for (let r = 0; r < CHURN_ROUNDS; r++) {
    const garbage: { i: number; s: string }[] = [];
    for (let i = 0; i < CHURN_PER_ROUND; i++) {
        garbage.push({ i: i, s: "churn-filler-" + r + "-" + i });
    }
    churnTouch += garbage.length;
}
console.log("CHURN_TOUCH", churnTouch);

let mismatches = 0;
for (let i = 0; i < RECORDS; i++) {
    const rec = records[i];
    if (rec.a !== fieldA(i) || rec.b !== fieldB(i)) {
        mismatches++;
        if (mismatches <= 5) {
            console.log("MISMATCH", i, rec.a, rec.b);
        }
    }
}
console.log("MISMATCHES", mismatches);

if (mismatches > 0) {
    throw new Error(
        "gc_parse_churn_layout_state: " +
            mismatches +
            " of " +
            RECORDS +
            " records corrupted after churn"
    );
}

console.log("PARSE_CHURN_LAYOUT_GATE_OK");
