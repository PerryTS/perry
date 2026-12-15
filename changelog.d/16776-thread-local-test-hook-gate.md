The stdout birth test hook in `perry-runtime` lives in its own `#[cfg(test)]` `thread_local!` block, so `scripts/check_thread_locals.py` and the local pre-push hook pass again on `main`.
