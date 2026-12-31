New cargo profile `lane` (`cargo build --profile lane`): release code
generation without LTO and with 16 codegen units, for unit tests and
correctness runs while working on perry. A one-line change in the program
facts crate rebuilds in about half the time of `--release`. Not for
measurements or releases; `release` and `perry-dev` are unchanged.
