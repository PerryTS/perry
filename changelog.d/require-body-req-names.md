fix(cjs): a `require` in a CommonJS module that uses a name like `_req_0` itself gets the module. The compiler gave that name to its own import, and the module's variable hid it.
