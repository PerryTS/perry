A `net` or `http` server no longer copies its list of open connections each time one closes. With 8,000 connections open, a connection that opens and closes takes 7 times fewer instructions.
