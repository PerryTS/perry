# SQL prefix stress probe (#9935)

This fixture uses the reported `drizzle-orm@0.44.7` query-construction code,
without a database, driver, credentials, or network requests. It checks the
exact SQL text and every parameter for the reported four-predicate SELECT and
a 40-extra-predicate variant that repeatedly grows the chunk/parameter arrays.
It retains previous query results and collects between constructing the head
and appending the tail, and after materializing SQL.

This is an investigation probe. Passing does **not** establish that the rare
Linux production failure is fixed, or exclude a driver/transaction/async path.
Failing gives a smaller boundary to investigate before involving MySQL.

Install and check against the Node version in `.node-version`:

```sh
cd tests/integration/release/packages/drizzle-sql-prefix
npm ci --ignore-scripts
node --expose-gc --experimental-strip-types entry.ts > node-out.txt
diff -u expected.txt node-out.txt
```

Run the usual release fixture using a compiler and static runtime built from
the same source tree:

```sh
PERRY_BIN=/absolute/path/to/perry bash fixture.sh
```

For a standalone stress run, compile once and execute the same binary plain and
under GC stress (a collection at every birth, freed memory poisoned):

```sh
"$PERRY_BIN" compile entry.ts -o out
PERRY_SQL_PREFIX_ITERATIONS=10000 ./out
env $(cat ../../../../../scripts/gc/stress.env) PERRY_SQL_PREFIX_ITERATIONS=10 \
  ./out > stress.out 2> stress.log
```

Start with few iterations: a stress run makes thousands of collections in only
ten. Scale it separately from the ordinary 1,000-iteration acceptance run.

Record exit status, the exact build commit/platform, stdout, and stderr. Use an
external timeout for unattended runs. An explicit `gc()` count only proves that
the fixture called `gc`; the `youngs=` and `fulls=` of the `[poison]` line on
stderr say how often the run collected.
If a verifier fails before a SQL assertion, preserve that diagnostic separately;
it is not proof that SQL lost its prefix. Issue #9942's hang/leak may be related,
but this fixture does not assume that connection.
