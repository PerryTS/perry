#!/usr/bin/env python3
"""Check the typed ledger for the native-table rows formerly named NR_PTR.

The Rust table is the executable declaration.  The TSV is the provider-side
inventory: it pins each runtime symbol to the result class and to the source
file whose implementation was read.  Keeping both sides checked prevents a
new row from silently inheriting the old, storage-free `NR_PTR` contract.
"""

from __future__ import annotations

import argparse
import re
import tempfile
from dataclasses import dataclass
from pathlib import Path


REPO = Path(__file__).resolve().parents[2]
TABLE_DIR = Path("crates/perry-codegen/src/lower_call/native_table")
LEDGER = Path("scripts/check/baselines/native_result_ledger.tsv")
# The campaign's textual census reported 372 `ret: NR_PTR` hits. Two were
# prose comments in fastify.rs, while one real row uses the positional `cr(...)`
# helper, leaving 371 executable declarations. The scanner parses declarations,
# not comments, and includes that helper row.
#
# +5 rows / +4 providers since then (#10738): #10658's `net.Socket` surface
# cluster landed in merge train 221 and grew `native_table/net_events.rs` from
# 53 to 58 typed rows, carrying four new runtime symbols —
# `js_ext_net_socket_on` (two rows: `on` and `addListener` share the symbol),
# `js_net_socket_prepend_listener`, `js_net_socket_prepend_once_listener` and
# `js_net_socket_unpipe`. Each returns its `handle: i64` argument unchanged, a
# `next_id_or_throw()` registry id rather than a heap address, so all four are
# NR_HANDLE_ID.
#
# -7 rows / -6 providers (native-binding removal campaign): the `fastify`
# npm binding was removed (#466) — its six pointer-kind rows
# (`js_fastify_app_server`/`create_with_opts`/`reply_header`/`reply_status`/
# `reply_type`/`req_headers`) and their `native_table/fastify.rs` rows are
# gone. The npm `typescript` binding was NOT removed in that PR (see #10765);
# it went later with the other pure-JS bindings, and Bun's
# `js_bun_transpiler_new` / `js_bun_build` stay classified under the renamed
# crate (perry-ext-typescript -> perry-ext-bun; its `js_typescript_*` rows
# were never pointer-kind, so neither count moved).
#
# -13 rows / -13 providers (#10708 + #10712, same campaign): removing the
# `lru-cache` binding dropped 2 pointer-kind rows / 2 providers
# (`js_lru_cache_new`, `js_lru_cache_set`; its `get`/`has`/`delete`/`size`
# rows were NR_F64 and never counted here), and removing `commander`
# dropped 11 (`js_commander_name`/`description`/`version`/`command`/
# `option`/`required_option`/`action`/`parse`/`opts`/`argument`/
# `args_array`). 369 -> 367 -> 356 rows and 320 -> 318 -> 307 providers;
# each figure is what `scripts/check/native_result_ledger.py` reports on the
# resolved tree, not arithmetic (#10739).
#
# -7 rows / -7 providers (9-package binding-audit batch): removing
# `node-forge` dropped 5 pointer-kind rows (`js_node_forge_certificate_
# from_pem`/`create_certificate`/`generate_key_pair`/`md_sha256_create`/
# `private_key_from_pem`), removing `cron` dropped 1
# (`js_cron_schedule`), and removing `exponential-backoff` dropped 1
# (`backOff`). `moment` had no rows in this ledger to begin with (its
# NR_STR/NR_F64/NR_VOID-returning FFI never counted here). 356 -> 349
# rows and 307 -> 300 providers; each figure is what the script reports
# on the resolved tree, not arithmetic.
#
# -35 rows / -21 providers (#10677 + #10680, same campaign): removing the
# `pg` binding dropped 7 pointer-kind rows / 7 providers (`js_pg_connect`/
# `create_pool`/`client_connect`/`client_query`/`client_end`/`pool_query`/
# `pool_end`), and removing `mysql2` dropped 28 rows across the `mysql2`
# and `mysql2/promise` specifiers / 14 providers (the two `release` rows
# were NR_VOID and never counted here, and each mysql2 provider serves both
# specifiers, so rows fall by twice the provider count). 349 -> 314 rows and
# 300 -> 279 providers; each figure is what the script reports on the
# resolved tree, not arithmetic (#10739).
#
# +7 rows / +7 providers (#11068): the previously unreachable ioredis
# `setex`, `ping`, and hash-command methods now have native-table rows. Each
# provider returns its newly allocated Promise pointer, matching the existing
# ioredis command rows. 314 -> 321 rows and 279 -> 286 providers.
#
# -12 rows / -12 providers (#10704): removing decimal.js/big.js/
# bignumber.js dropped the 12 NR_HANDLE_ID-classified js_decimal_*
# providers from the ledger (abs/ceil/div_value/floor/minus_value/
# mod_value/neg/plus_value/pow/round/sqrt/times_value) along with
# their table rows in the deleted native_table/async_decimal.rs. The
# other ~13 js_decimal_* runtime symbols the old table declared
# (cmp/eq/gt/lt variants, to_string, from_number, etc.) returned
# NR_F64/NR_JS_VALUE-ish kinds this ledger never classified, so they
# don't move this count. 321 -> 309 rows and 286 -> 274
# providers; each figure is what the script reports on the resolved
# tree, not arithmetic (#10739 -- these are CHAINED ABSOLUTES, so the
# base moved when #11068 landed and the delta had to be re-derived).
#
# -17 rows / -16 providers (native ioredis binding removal): deleting
# `perry-ext-ioredis` dropped every `module: "ioredis"` row from
# native_table/databases.rs. 16 distinct js_ioredis_* providers were
# classified here (15 NR_GCPTR command promises + NR_HANDLE_ID
# `js_ioredis_new`); `js_ioredis_quit` backed two rows (`quit` and
# `disconnect`), and `connect` was NR_PROMISE and never counted. 309 -> 292
# rows and 274 -> 258 providers; each figure is what the script reports on
# the resolved tree, not arithmetic.
#
# +2 rows / +2 providers (#11251): a typed `net.Server` gained
# `prependListener` / `prependOnceListener` rows in
# native_table/net_classes_state.rs, backed by
# `js_net_server_prepend_listener` and `js_net_server_prepend_once_listener`.
# Like `js_net_server_once`, each returns its `handle: i64` argument
# unchanged (a registry id, not a heap address), so both are NR_HANDLE_ID.
# 292 -> 294 rows and 258 -> 260 providers; each figure is what the script
# reports on the resolved tree, not arithmetic.
#
# -12 rows / -12 providers (native mongodb binding removal): deleting
# `perry-ext-mongodb` dropped every `module: "mongodb"` row from
# native_table/databases.rs. 12 js_mongodb_* providers were classified here
# (10 NR_GCPTR promises -- the nine collection `_value` wrappers and
# `js_mongodb_client_close` -- plus NR_HANDLE_ID `js_mongodb_client_db` and
# `js_mongodb_db_collection`); the two `connect` rows were NR_PROMISE and
# never counted. 294 -> 282 rows and 260 -> 248 providers; each figure is
# what the script reports on the resolved tree, not arithmetic.
#
# -6 +1 rows / -3 +1 providers (#11482, native ABI mismatch fixes for #11408):
# the six `http.Agent` getter rows (`js_http_agent_sockets`, `..._free_sockets`,
# `..._requests`, each on the http and https specifiers) were declared
# NR_JS_VALUE but the runtime returns a NaN-boxed double, so they are now
# NR_F64 and leave this pointer-kind ledger (their 3 providers with them);
# `js_ws_on` was declared NR_I32
# but returns the socket handle id, so it is now NR_HANDLE_ID and enters it,
# with its provider classified in the ledger TSV.
# 282 -> 277 rows, 248 -> 246 providers; each figure is what the script reports on
# the resolved tree, not arithmetic.
# +2 providers / unchanged rows (#11757): cork and uncork replace two
# noop-self rows, but return the same registry handle unchanged. The shared
# noop provider remains used by other methods, so retain it and classify both
# new providers as NR_HANDLE_ID. writableCorked returns NR_F64 and is not part
# of this pointer-kind ledger.
# -13 rows / -11 providers (#10508): an EventEmitter is an ordinary object, so
# the events instance-method rows and the EventEmitterHandle providers they
# resolved to are deleted with the handle path. 277 -> 264 rows, 248 -> 237
# providers, as the script reports on the resolved tree.
# -11 rows / -8 providers (#11919 item 3b): the seven domain rows that
# returned one of four registry-handle providers now return ordinary
# NaN-boxed objects, as do AsyncHook create/enable/disable and
# AsyncResource.emitDestroy. The last NR_FOREIGN_PTR rows are gone with the
# raw Box representation. Removing the now-unused receiver rows also removes
# the classified AsyncResource.bind pointer result. 264 -> 252 rows,
# 237 -> 228 providers.
# -16 rows / -13 providers (#11919 node:sqlite): DatabaseSync, StatementSync,
# SQLTagStore and Session are ordinary objects; their receiver rows are
# deleted and the three call-form rows return NR_F64. The bun:sqlite rows that
# reused node providers now name their own bun providers. 252 -> 236 rows,
# 228 -> 215 providers, as the script reports on the resolved tree.
# B2b: 22 zlib rows now return plain NaN-boxed values through the binding.
# Resynced to the native table after the net/http/tui providers moved to ordinary
# NaN-boxed objects (payload_abi, raw_owner): 214 -> 180 rows, 193 -> 168 providers,
# as the script reports on the resolved tree.
# +2 rows / +2 providers (better-sqlite3 Statement#columns()/safeIntegers()):
# `js_sqlite_stmt_columns` always returns a fresh `js_array_alloc` array
# (empty for a dead handle), so NR_GCPTR; `js_sqlite_stmt_safe_integers`
# returns its `stmt_handle` argument unchanged so the call chains, a registry
# id, so NR_HANDLE_ID. 180 -> 182 rows, 168 -> 170 providers.
# -2 rows / -2 providers (native nodemailer binding removal): deleting
# `perry-ext-nodemailer` dropped the `module: "nodemailer"` rows from
# native_table/utils_crypto.rs; `sendMail` / `verify` were NR_GCPTR promises
# (`createTransport` was NR_F64 and never counted). 182 -> 180 rows,
# 170 -> 168 providers, as the script reports on the resolved tree.
# -8 rows / -8 providers (native cheerio binding removal): deleting
# `perry-ext-cheerio` dropped the `module: "cheerio"` rows from
# native_table/media.rs; `load` and the seven selection-returning methods were
# NR_HANDLE_ID (the string/number/bool readers never counted). 180 -> 172
# rows, 168 -> 160 providers, as the script reports on the resolved tree.
# -10 rows / -10 providers (native lodash shim removal): deleting
# perry-stdlib's `lodash.rs` dropped the `module: "lodash"` rows from
# native_table/thread_lodash.rs; the ten array-returning helpers (`chunk`,
# `compact`, `drop`, `flatten`, `uniq`, `reverse`, `take`, `range`, `times`,
# `tail`) were NR_GCPTR (the number/string ones never counted). 172 -> 162
# rows, 160 -> 150 providers, as the script reports on the resolved tree.
# -1 row / -1 provider (native ethers binding removal): deleting
# `perry-ext-ethers` dropped the `module: "ethers"` rows from
# native_table/extras.rs; `Wallet.createRandom` was its only classified row
# (NR_JS_VALUE -- the string-returning utilities never counted). 162 -> 161
# rows, 150 -> 149 providers, as the script reports on the resolved tree.
# -3 rows / -3 providers (native undici binding removal): deleting
# `perry-ext-undici` dropped native_table/undici.rs; `ProxyAgent`, `Agent`
# and `getGlobalDispatcher` were NR_HANDLE_ID (the promise and void rows
# never counted). 161 -> 158 rows, 149 -> 146 providers, as the script
# reports on the resolved tree.
# -1 row / -1 provider (npm `ws` mapping removal): npm `ws` compiles from
# source, so the `WebSocketServer` rows left native_table/ws_events.rs (the
# global `WebSocket` client rows stay, under the internal `__websocket__`
# key); `js_ws_server_new` was the only classified one (the rest returned
# NR_F64 / NR_VOID / NR_BOOL_I32). 158 -> 157 rows, 146 -> 145 providers, as
# the script reports on the resolved tree.
# +1 row / +1 provider (#14008): bcrypt.genSalt exposes the existing
# js_bcrypt_gen_salt provider, which returns a newly allocated Promise.
# 157 -> 158 rows, 145 -> 146 providers.
# -2 rows / -2 providers (#15715): the global `WebSocket` is an EventTarget
# built by `js_web_socket_new`, so its constructor (js_ws_connect) and `on`
# (js_ws_on) rows left native_table/ws_events.rs. 158 -> 156 rows,
# 146 -> 144 providers, as the script reports on the resolved tree.
# +8 rows / +6 providers (readline listener methods): `on` returns the interface,
# and `once`, `off` and the rest of the emitter's methods have rows of their own.
# +1 row / +1 provider: `setMaxListeners` returns the interface.
EXPECTED_ROWS = 149
# -6 rows / -5 providers (cc514a0bbc "Construct HTTP servers on their JavaScript
# receiver"): the node http server rows left native_table/http_server.rs.
# 156 -> 150 rows, 144 -> 139 providers.
# -2 rows / -2 providers (better-sqlite3 Statement raw()/safeIntegers()): both
# go through the extension's method dispatch, which sees the argument count.
# 150 -> 148 rows, 139 -> 137 providers.
# -6 rows / -5 providers (f80f1abb999 "deliver server events on the public
# receiver"): the node https server rows left native_table/http_server.rs or
# became NR_F64. +1 row / +1 provider (09383be36a4): `eventNames` of a TLS
# server. Earlier merges had left both counts too high. 148 -> 140 rows,
# 137 -> 131 providers; each figure is what the script reports on the
# resolved tree, not arithmetic.
EXPECTED_PROVIDERS = 138
KINDS = {
    "NR_GCPTR",
    "NR_NULLABLE_GCPTR",
    "NR_HANDLE_ID",
    "NR_REFERENCE",
    "NR_JS_VALUE",
}
RET_RE = re.compile(r"\bret:\s*(NR_[A-Z0-9_]+)\b")
RUNTIME_RE = re.compile(r'\bruntime:\s*"([^"]+)"')


class LedgerError(RuntimeError):
    pass


@dataclass(frozen=True)
class Row:
    source: Path
    line: int
    runtime: str
    kind: str


@dataclass(frozen=True)
class Provider:
    kind: str
    source: Path
    rust_return: str


def scan_rows(root: Path, table_dir: Path) -> list[Row]:
    rows: list[Row] = []
    for source in sorted((root / table_dir).rglob("*.rs")):
        lines = source.read_text().splitlines()
        for index, line in enumerate(lines):
            if line.lstrip().startswith("//"):
                continue
            ret = RET_RE.search(line)
            positional = re.fullmatch(r"\s*(NR_[A-Z0-9_]+),\s*", line)
            if not ret and not positional:
                continue
            kind = (ret or positional).group(1)
            if kind == "NR_PTR":
                raise LedgerError(
                    f"{source.relative_to(root)}:{index + 1}: legacy NR_PTR row"
                )
            if kind not in KINDS:
                continue
            runtime = None
            if ret:
                for previous in reversed(lines[:index]):
                    match = RUNTIME_RE.search(previous)
                    if match:
                        runtime = match.group(1)
                        break
                    if "NativeModSig {" in previous:
                        break
            else:
                strings: list[str] = []
                for previous in reversed(lines[:index]):
                    strings.extend(re.findall(r'"([^"]+)"', previous))
                    if re.search(r"\bcr\s*\(", previous):
                        break
                if len(strings) >= 2:
                    runtime = strings[-2]
            if runtime is None:
                raise LedgerError(
                    f"{source.relative_to(root)}:{index + 1}: typed row has no runtime symbol"
                )
            rows.append(Row(source.relative_to(root), index + 1, runtime, kind))
    return rows


def read_providers(root: Path, ledger_path: Path) -> dict[str, Provider]:
    path = root / ledger_path
    providers: dict[str, Provider] = {}
    for line_number, line in enumerate(path.read_text().splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 4:
            raise LedgerError(f"{ledger_path}:{line_number}: expected four TSV fields")
        symbol, kind, source_text, rust_return = fields
        if symbol in providers:
            raise LedgerError(f"{ledger_path}:{line_number}: duplicate provider {symbol}")
        if kind not in KINDS:
            raise LedgerError(
                f"{ledger_path}:{line_number}: provider {symbol} lacks a result class"
            )
        source = Path(source_text)
        provider_path = root / source
        if not provider_path.is_file():
            raise LedgerError(
                f"{ledger_path}:{line_number}: provider source does not exist: {source}"
            )
        definition = re.compile(rf"\bfn\s+{re.escape(symbol)}\s*\(")
        if not definition.search(provider_path.read_text()):
            raise LedgerError(
                f"{ledger_path}:{line_number}: {source} does not declare {symbol}"
            )
        providers[symbol] = Provider(kind, source, rust_return)
    return providers


def check(
    root: Path,
    table_dir: Path = TABLE_DIR,
    ledger_path: Path = LEDGER,
    expected_rows: int = EXPECTED_ROWS,
    expected_providers: int = EXPECTED_PROVIDERS,
) -> dict[str, int]:
    rows = scan_rows(root, table_dir)
    providers = read_providers(root, ledger_path)
    if len(rows) != expected_rows:
        raise LedgerError(f"expected {expected_rows} classified rows, found {len(rows)}")
    if len(providers) != expected_providers:
        raise LedgerError(
            f"expected {expected_providers} classified providers, found {len(providers)}"
        )

    used: set[str] = set()
    counts = {kind: 0 for kind in sorted(KINDS)}
    for row in rows:
        provider = providers.get(row.runtime)
        if provider is None:
            raise LedgerError(
                f"{row.source}:{row.line}: provider {row.runtime} lacks a class"
            )
        if provider.kind != row.kind:
            raise LedgerError(
                f"{row.source}:{row.line}: {row.runtime} is {row.kind}, "
                f"provider ledger says {provider.kind}"
            )
        used.add(row.runtime)
        counts[row.kind] += 1

    stale = sorted(set(providers) - used)
    if stale:
        raise LedgerError(f"stale provider ledger entries: {', '.join(stale)}")
    return {kind: count for kind, count in counts.items() if count}


def self_test() -> None:
    with tempfile.TemporaryDirectory(prefix="native-result-ledger-") as tmp:
        root = Path(tmp)
        tables = root / "tables"
        providers = root / "providers"
        tables.mkdir()
        providers.mkdir()
        provider = providers / "fixture.rs"
        provider.write_text('pub extern "C" fn fixture_provider() -> *mut u8 { panic!() }\n')
        ledger = root / "ledger.tsv"
        ledger.write_text(
            "# runtime_symbol\tresult_kind\tprovider_source\tprovider_return\n"
            "fixture_provider\tNR_GCPTR\tproviders/fixture.rs\t*mut u8\n"
        )
        good = (
            'NativeModSig {\n    runtime: "fixture_provider",\n'
            "    ret: NR_GCPTR,\n}\n"
        )
        table = tables / "fixture.rs"
        table.write_text(good)
        check(root, Path("tables"), Path("ledger.tsv"), 1, 1)

        # Sabotage: restoring the erased result kind must turn the gate red.
        table.write_text(good.replace("NR_GCPTR", "NR_PTR"))
        try:
            check(root, Path("tables"), Path("ledger.tsv"), 1, 1)
        except LedgerError as error:
            if "legacy NR_PTR" not in str(error):
                raise
        else:
            raise LedgerError("self-test accepted a planted NR_PTR row")

        # Sabotage: a table/provider disagreement must also turn it red.
        table.write_text(good.replace("NR_GCPTR", "NR_HANDLE_ID"))
        try:
            check(root, Path("tables"), Path("ledger.tsv"), 1, 1)
        except LedgerError as error:
            if "provider ledger says" not in str(error):
                raise
        else:
            raise LedgerError("self-test accepted an unclassified provider declaration")
    print("native_result_ledger self-test passed (NR_PTR and provider-class sabotages rejected)")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    try:
        if args.self_test:
            self_test()
        else:
            counts = check(REPO)
            rendered = " ".join(f"{kind}={count}" for kind, count in sorted(counts.items()))
            print(
                "native_result_ledger passed: "
                f"{EXPECTED_ROWS} rows, {EXPECTED_PROVIDERS} providers; {rendered}"
            )
    except (LedgerError, OSError) as error:
        print(f"native_result_ledger FAILED: {error}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
