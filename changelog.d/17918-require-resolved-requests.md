`require(path)` and `require.resolve(path)` with a path computed at run time look the file up on disk once per directory and request, as in Node, not at every call.
