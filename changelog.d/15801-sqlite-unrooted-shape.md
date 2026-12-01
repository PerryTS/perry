Tests: the better-sqlite3 statement-flags test binds its path apart from the handle id, so the unrooted-local scanner no longer reads the id as a heap pointer.
