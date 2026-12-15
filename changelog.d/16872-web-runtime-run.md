### Added

- `perry run web-runtime` compiles a page into a scratch directory, serves it on `127.0.0.1` at a free port (GET and HEAD only, files below that directory only), prints the URL, opens the browser and runs until Ctrl-C. `--no-open` skips the browser, which is also skipped for `--format json`, on CI and on a Linux session without a display. `perry run web` and `perry publish web` still use the legacy backend, and `perry publish web-runtime` is refused until the build hub has a web-runtime target.
