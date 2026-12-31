Linking or evaluating a `vm.SourceTextModule` or `vm.SyntheticModule` while a collection runs no longer reads the module, or the list of its linked modules, at an old address, which could crash.
