The thread-local ledger (`scripts/thread_local_cold_allowlist.json`) records
the reactive core's declarations in `perry-ui` and drops the backend
`state.rs` entries the move left stale, so `scripts/check_thread_locals.py`
and the pre-push hook pass on `main` again.
