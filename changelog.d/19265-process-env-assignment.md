`process.env = {...}` now replaces `process.env`: every later read, write and delete uses the new value, and a program that never assigns it keeps the fast read.
