- **Windows links that use a net, http or zlib wrapper beside another one.** In
  an LTO-built stdlib archive several objects referred to one runtime layout
  symbol, each with its own weak default, and MSVC's `link.exe` rejects that
  with LNK1227. The runtime's reader is again the only reference (#14960).
