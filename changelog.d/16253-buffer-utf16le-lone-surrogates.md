`Buffer#toString('utf16le')` (and `'ucs2'`) keeps an unpaired surrogate as that code unit instead of replacing it with U+FFFD, as Node does, so the decoded string is not well formed (#15735).
