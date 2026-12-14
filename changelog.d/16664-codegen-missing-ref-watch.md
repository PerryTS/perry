A build with nothing changed no longer recompiles `perry-codegen` and the `perry` binary when the branch ref is packed: the codegen build script watches only git paths that exist.
