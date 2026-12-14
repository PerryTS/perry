- **Thread-local check covers every runtime-linked crate.**
  `scripts/check_thread_locals.py` now scans every workspace crate linked with
  `perry-runtime`, not only the runtime itself, and the pre-push hook runs it.
