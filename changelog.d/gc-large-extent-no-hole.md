Fixed memory corruption where a minor collection could pack promoted objects into a dead large-array extent whose mark bits only cover its first MiB.
