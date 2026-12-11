`[native-library."<pkg>"]` in `perry.toml` is read from the entry file's
project. It was looked up in the common folder of all compiled modules, which
lies above the project when a package is linked into `node_modules`, so
`features` and `default-features` were skipped without a message. A build whose
features change because of this says so on stderr.
