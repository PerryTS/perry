The JS backend's object rest (`const {a, ...r} = o`) no longer erases the
module emitted before it, and its destructuring is valid for two or more
excluded keys, keys that are not identifiers, and no excluded keys at all.
A call whose callee is not a plain reference (an object-literal or assignment
IIFE) is parenthesized, and a module defines the lowering helpers it calls
(`js_object_literal_to_property_key`, `js_to_property_key`,
`requireObjectCoercible`, `js_object_define_accessor`, the object-literal
define, spread and prototype helpers, `js_process_exit_code_set`).
