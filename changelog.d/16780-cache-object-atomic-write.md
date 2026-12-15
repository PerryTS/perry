- **Concurrent compiles no longer link a half-written cache file.** Compiles
  of one project share `node_modules/.cache/perry`, and a link could read
  `perry_absent_lazy_hook.o` or a function-layout file while another compile
  rewrote it (`ld: file is empty`). These files are now written beside the
  final name and renamed into place.
