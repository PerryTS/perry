GC: a copying minor no longer queues an ordinary object that has no edge for
it to visit (R-LEAF-NO-SCAN). The decision is made once, when the object is
copied, from its header, its meta word and its shape record: no meta, not a
weak holder or arguments object, every live inline lane non-pointer, no ConstFn
lane or evaluation holder, and a keys edge the shape table already roots with
the old-carrier note a no-op (a copy that stays young needs an old, cache or
external carrier; any other receiver needs its shape already noted
old-carried). Nothing is stored. Test and debug builds check every skipped
object against the generic walk.
gchostile fragment: -13.7% instructions (75.91e9 -> 65.51e9), whole program -7.2%.
