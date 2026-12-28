Programs that import through `export *` modules compile and rebuild faster: each exported name is resolved once per module graph instead of once per import.
