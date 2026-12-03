class OnlyInDormant {
    marker() { return 73; }
}
function dormant() { return new OnlyInDormant().marker(); }
function live() { return 1; }
function box(f: () => number) { return { f }; }
const used = box(live);
const unused = box(dormant);
console.log(unused.f());
