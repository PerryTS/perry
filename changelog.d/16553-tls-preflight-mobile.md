A program that imports `node:http`, `net` or `ws` links on Android and iOS.
perry-ext-net called `js_tls_client_preflight`, which only the desktop
stdlib's `tls` module defines; on those targets the hook now returns 0, as it
already did on WASI, since no in-process stdlib TLS server exists there to
select callbacks on.
