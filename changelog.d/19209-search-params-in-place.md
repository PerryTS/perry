`URLSearchParams` edits its list in place: `set`, `append` and `delete` no longer copy every name and value, and `toString()` writes one buffer.
