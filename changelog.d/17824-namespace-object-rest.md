Object rest on a builtin namespace copies its members: `const { errno, ...rest } = os.constants` left `rest` with only an internal `__module__` key.
