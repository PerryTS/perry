Fixed a CommonJS file that has a top-level `return` and uses none of `exports`, `module` and `require`: it did not compile (#17983).
