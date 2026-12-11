Reads of another module's `const` object, array or number compile as they do
in the module that declares it. Where the whole-program facts prove which
top-level `const` an import names, the importer reads the exporter's module
global with the exporter's facts, so `GRID.cell` and `TABLE[i]` need no runtime
helper. A `let`, a module in an import cycle, a module that can load another
one later, and String, BigInt, Symbol or function values keep the checked
read, as does a name used inside a closure written in a `perry/thread` call.
A grid lookup through two imported tables retires 534 instructions per call,
from 5,295. A function a thread calls now reads an imported table's elements
where it used to read `NaN`.
