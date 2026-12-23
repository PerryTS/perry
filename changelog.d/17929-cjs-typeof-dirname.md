`typeof __dirname` and `typeof __filename` are `"string"` in a CommonJS file. They were `"undefined"`, so code that chooses its environment by them took the branch for browsers or ES modules.
