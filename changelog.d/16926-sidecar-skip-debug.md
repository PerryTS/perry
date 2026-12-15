### Performance

- Compiling against a runtime built with debug information is faster: the check that binds the GC effects table to the runtime archive no longer reads the debug sections. Sidecars written by an older `perry-gc-effects` must be regenerated with `scripts/gc_call_effects/sidecars.sh`.
