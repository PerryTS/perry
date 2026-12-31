Closing an `fs.watch` watcher always runs its `close` listeners: a collection during the close could free them before they were called.
