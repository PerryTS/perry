FIXTESTS (2026-12-08): head 10b3b28963 on origin/main 9f18d090f1, 4 commits, bundle /root/DYNP/dynp2/fixtests/fixtests.bundle.
- abi catalog: HTTP_SERVER moved to its sorted row, NATIVE_LAYOUT_ROWS 137 (cc514a0bbc appended it).
- runtime delete-step test: as_pointer on a STRING_TAG value; now as_string_ptr. It failed alone and in its module too.
- native init test: the 53ee51490f sweep flipped the negative assertion; restored #[no_mangle].
- compile env audit: the scanner was blind to env_count/env/env_os, so the audit had stopped since 85ad782380 and 67 unaudited reads piled up. Now 50 PERRY_FACTS_* switches are keyed (cache keys change once) and 17 diagnostic or test reads are excluded.
- Suites: abi 16/0, runtime 7283/0, perry bin 1684/0. Gates can drop these 4 exclusions once this lands.
- wpfacts --lib: 128 fail on main; the set is identical from crate dir and repo root. All are assertion failures in test files; no solver panics.
