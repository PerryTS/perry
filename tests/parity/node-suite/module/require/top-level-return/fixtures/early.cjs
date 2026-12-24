var seen = [typeof this];
function f() { return 1; }
if (f()) { globalThis.returned = seen.join(); return; }
globalThis.returned = "went on";
