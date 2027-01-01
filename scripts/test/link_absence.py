#!/usr/bin/env python3
"""HWS: linked-symbol absence, live positive witnesses, and retainer diagnostics.

Run after build-perry and gc_call_effects/sidecars.sh. Requires the pinned Node,
LLVM nm/cxxfilt, and (on ELF) LLVM 23 lld. Every RUNTIME_INSTALLS hook must own a
fixture; adding a hook without coverage fails closed. Rules are fixture comments,
not another runtime feature inventory. Unhooked rules explicitly say so.

--record-known-failures writes the initial HWS2 symbol exceptions for this host.
Review that diff: it is never used by CI. Removing the last leak requires removing
its exception, so subsequent regressions fail. New symbols fail even within an
already leaking subsystem. Existing exceptions are names, never byte budgets.
"""
import fnmatch
import argparse
import json
import os
from pathlib import Path
import platform
import re
import socket
import shutil
import shlex
import struct
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests/integration/link_absence"
NEGATIVES = {
    "hello": None,
    "without_math": ["global_math"],
    "without_regex": ["regex_engine", "regex_unicode"],
    "stdlib_without_regex_unicode": ["regex_unicode"],
    "without_node_stream": ["node_stream"],
    "named_fs_callee": ["node_stream"],
    "named_fs_value": ["node_stream"],
    "named_fs_promises_value": ["node_stream"],
    "named_fs_constants": ["node_stream"],
    "named_util_types": [],
    "named_events_constructor": [],
    "events_without_process_hooks": [],
    "web_streams_without_compression": [],
    "without_json": ["global_json", "json_tape"],
    "bun_file_without_json": ["global_json", "json_tape"],
    "without_turnloop_net": ["turnloop_net"],
    "net_without_tls_server": [],
    "without_turnloop": ["turnloop"],
    "without_bigint": ["bigint"],
    "without_proxy": ["proxy"],
    "without_url": ["url_engine", "global_url"],
    "without_fs": ["fs"],
    "without_thread": ["thread"],
    "without_date": ["date"],
    "without_perf_hooks": ["perf_hooks"],
    "without_os": ["os"],
    "without_wasi": ["wasi"],
    "without_event_target": ["event_target"],
    "without_typedarray": ["typedarray"],
    "without_collections": ["collections"],
    "without_promises": ["promise_api"],
    "without_object_statics": ["object_statics"],
    "without_proc_ipc": ["proc_ipc"],
    "without_bun_cli": ["bun_cli_utils"],
    "without_node_test": ["mod_node_test"],
    "without_temporal": ["temporal"],
    "without_dgram": ["mod_dgram"],
    "without_wasm": ["wasm_host"],
    "without_segmenter": ["intl_segmenter"],
    "without_intl_display_names": ["intl_display_names"],
    "dyn_eval_without_intl_display_names": ["intl_display_names"],
    "without_node_api_host": ["node_api_host"],
    "without_normalize": ["string_normalize"],
    "without_collation": ["intl_collation"],
    "without_diagnostics": ["diagnostics", "gc_diagnostics"],
    "without_dyn_eval": ["dyn_eval"],
    "dyn_eval_without_intl": ["intl_namespace", "temporal", "diagnostics", "proc_ipc", "mod_node_test", "mod_http2_constants"],
    "without_messaging": ["messaging"],
    "without_async_hooks": ["async_hooks"],
    "without_bigint_querystring": ["bigint"],
    "fs_promises_without_streams": ["bundled_web_streams"],
    "fs_read_loop_without_streams": ["bundled_web_streams"],
    "cjs_json_query": ["url_engine", "mod_dgram", "bundled_web_streams"],
}


def run(cmd, *, cwd=None, env=None, timeout=180, input=None):
    return subprocess.run([str(x) for x in cmd], cwd=cwd, env=env,
                          capture_output=True, timeout=timeout, input=input)


def run_witness(cmd, *, cwd, options):
    data = options["stdin"].encode() if options["stdin"] is not None else None
    if options["ipc_driver"]:
        driver = cwd / options["ipc_driver"]
        shutil.copyfile(FIXTURES / options["ipc_driver"], driver)
        return run(["node", driver, json.dumps([str(x) for x in cmd])], cwd=cwd,
                   input=data, timeout=10)
    if options["ipc"] is None:
        return run(cmd, cwd=cwd, input=data)
    # Node and Perry adopt the same inherited fd and newline JSON framing.
    # Keep the parent endpoint open until the child exits, so EOF cannot race
    # the callback. A missing delivery times out instead of passing silently.
    parent, child = socket.socketpair()
    with parent, child:
        env = {**os.environ, "NODE_CHANNEL_FD": str(child.fileno()),
               "NODE_CHANNEL_SERIALIZATION_MODE": "json"}
        with subprocess.Popen([str(x) for x in cmd], cwd=cwd, env=env,
                              pass_fds=(child.fileno(),), stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
            child.close()
            try:
                parent.sendall((json.dumps(options["ipc"])+"\n").encode())
                stdout, stderr = process.communicate(data, timeout=10)
                if options["ipc_reply"] is not None:
                    parent.settimeout(1)
                    payload = bytearray()
                    while chunk := parent.recv(65536):
                        payload.extend(chunk)
                    messages = [json.loads(line) for line in payload.splitlines() if line]
                    assert messages == [options["ipc_reply"]], f"IPC reply mismatch: {messages!r}"
            except BaseException:
                process.kill()
                process.communicate()
                raise
            return subprocess.CompletedProcess(cmd, process.returncode, stdout, stderr)


def checked(cmd, **kwargs):
    result = run(cmd, **kwargs)
    if result.returncode:
        raise RuntimeError(f"{cmd[0]} exited {result.returncode}: "
                           + (result.stdout + result.stderr).decode(errors="replace")[-4000:])
    return result.stdout.decode(errors="replace")


def tool(name):
    prefix = os.environ.get("LLVM_SYS_231_PREFIX")
    candidate = Path(prefix)/"bin"/name if prefix else None
    value = (os.environ.get(name.upper().replace("-", "_"))
             or (str(candidate) if candidate and candidate.is_file() else None)
             or shutil.which(name))
    if not value:
        raise RuntimeError(f"required tool {name} missing (use setup-llvm23)")
    return value


def native_install_hooks():
    native_source = (ROOT / "crates/perry-codegen/src/nm_install.rs").read_text()
    native_section = native_source.split("const NM_INSTALL_SYMBOLS:", 1)[1].split("\n];", 1)[0]
    return set(re.findall(r'"(js_\w+)"', native_section))


def witness_options(path):
    source = path.read_text()
    argv = re.search(r"^// HWS argv: (.+)$", source, re.M)
    argv = json.loads(argv[1]) if argv else ["world"]
    assert isinstance(argv, list) and all(isinstance(arg, str) for arg in argv), f"{path}: argv must be a JSON string list"
    oracle = re.search(r"^// HWS node: (.+)$", source, re.M)
    oracle = oracle[1] if oracle else None
    if oracle:
        assert Path(oracle).name == oracle and Path(oracle).suffix in (".js", ".mjs", ".ts"), f"{path}: Node oracle must be a sibling source filename"
        assert (FIXTURES / oracle).is_file(), f"{path}: missing Node oracle {oracle}"
    stdin=re.search(r"^// HWS stdin: (.+)$",source,re.M)
    stdin=json.loads(stdin[1]) if stdin else None
    assert stdin is None or isinstance(stdin,str), f"{path}: stdin must be a JSON string"
    ipc = re.search(r"^// HWS ipc: (.+)$", source, re.M)
    ipc = json.loads(ipc[1]) if ipc else None
    assert ipc is None or isinstance(ipc, dict), f"{path}: ipc must be a JSON object"
    reply = re.search(r"^// HWS ipc reply: (.+)$", source, re.M)
    reply = json.loads(reply[1]) if reply else None
    assert reply is None or isinstance(reply, dict), f"{path}: ipc reply must be a JSON object"
    assert reply is None or ipc is not None, f"{path}: ipc reply requires an inherited IPC channel"
    driver = re.search(r"^// HWS ipc driver: (.+)$", source, re.M)
    driver = driver[1] if driver else None
    if driver:
        assert Path(driver).name == driver and Path(driver).suffix == ".mjs", f"{path}: IPC driver must be a sibling .mjs"
        assert (FIXTURES / driver).is_file(), f"{path}: missing IPC driver {driver}"
        assert ipc is None and reply is None, f"{path}: use a driver or JSON IPC transport"
    return {"argv": argv, "node": oracle,"stdin":stdin,"ipc":ipc,"ipc_reply":reply,"ipc_driver":driver}


def inventory():
    source = (ROOT / "crates/perry/src/commands/stdlib_installs.rs").read_text()
    section = source.split("const RUNTIME_INSTALLS:", 1)[1].split("\n];", 1)[0]
    hooks = set(re.findall(r'"(js_runtime_install_\w+)"', section))
    assert hooks, "RUNTIME_INSTALLS not found"
    stdlib_section = source.split("const INSTALLS:", 1)[1].split("\n];", 1)[0]
    stdlib_hooks = set(re.findall(r'"(js_stdlib_install_\w+)"', stdlib_section))
    native_hooks = native_install_hooks()
    fixtures = {}
    for path in sorted(FIXTURES.glob("*.ts")):
        if path.stem in NEGATIVES:
            continue
        source = path.read_text()
        hook = re.search(r"^// HWS hook: (.+)$", source, re.M)
        rule = re.search(r"^// HWS prefixes: (.+)$", source, re.M)
        assert hook and rule, f"{path}: missing hook/prefix declaration"
        hook = hook[1]
        assert hook in hooks | stdlib_hooks | native_hooks or hook == "none (no hook yet)", f"{path}: unknown hook {hook}"
        prefixes = rule[1].split("|")
        implementation_rule = re.search(r"^// HWS implementations: (.+)$", source, re.M)
        implementations = implementation_rule[1].split("|") if implementation_rule else []
        assert all(implementations), f"{path}: empty implementation matcher"
        assert all(prefixes), f"{path}: empty prefix matches every symbol"
        if hook in hooks | stdlib_hooks | native_hooks:
            prefixes.append(hook)
        options = witness_options(path)
        companion = re.search(r"^// HWS companion: (.+)$", source, re.M)
        fixtures[path.stem] = {"hook": hook, "prefixes": prefixes, "implementations": implementations,
                               "companion": companion[1] if companion else None,
                               "native_hook": hook in native_hooks, "argv": options["argv"]}
    for name, fixture in fixtures.items():
        parent = fixture["companion"]
        if parent:
            assert parent in fixtures and parent != name, f"{name}: unknown companion owner {parent}"
            owner = fixtures[parent]
            assert not owner["companion"], f"{name}: companion owner is itself a companion"
            assert set(fixture["prefixes"]) <= set(owner["prefixes"]), f"{name}: companion symbols lack an absence rule"
    covered = {f["hook"] for f in fixtures.values()}
    assert hooks <= covered, f"new runtime hooks need positive witnesses: {sorted(hooks-covered)}"
    return fixtures


def text_bounds(binary):
    """Read the exact executable text section bounds, including Mach-O padding."""
    data = binary.read_bytes()
    if data[:4] == b"\x7fELF":
        assert data[4:6] == b"\x02\x01", "expected little-endian ELF64"
        shoff = struct.unpack_from("<Q", data, 40)[0]
        entsize, count, names_index = struct.unpack_from("<HHH", data, 58)
        headers = [struct.unpack_from("<IIQQQQIIQQ", data, shoff+i*entsize) for i in range(count)]
        strings = headers[names_index]
        names = data[strings[4]:strings[4]+strings[5]]
        for row in headers:
            if names[row[0]:].split(b"\0",1)[0] == b".text":
                return row[3], row[3]+row[5]
    elif data[:4] == b"\xcf\xfa\xed\xfe":
        commands = struct.unpack_from("<I", data, 16)[0]
        offset = 32
        for _ in range(commands):
            command, size = struct.unpack_from("<II", data, offset)
            if command == 0x19:  # LC_SEGMENT_64
                nsects = struct.unpack_from("<I", data, offset+64)[0]
                for index in range(nsects):
                    section = offset+72+index*80
                    name, segment, address, length = struct.unpack_from("<16s16sQQ", data, section)
                    if name.rstrip(b"\0") == b"__text" and segment.rstrip(b"\0") == b"__TEXT":
                        return address, address+length
            offset += size
    raise RuntimeError(f"cannot locate text section in {binary}")


def canonical(name):
    # A symbol is named by what it is. ThinLTO's promotion suffix
    # (`.llvm.<module hash>`, printed as ` (.llvm.N)`) and the legacy
    # mangling hash are not: the module hash changes with the build's source
    # paths, so the same function spells differently on CI and on a local
    # host (Apple's final symbol table drops the suffix already).
    name = re.sub(r" \(\.llvm\.[0-9]+\)$", "", name)
    return re.sub(r"::h[0-9a-f]{16}$", "", name)


def symbols(binary, nm, demangler):
    lo, hi = text_bounds(binary)
    # Infer spans by address on both formats; Mach-O nlist has no st_size.
    lines = checked([nm, "--format=posix", "--numeric-sort", "--defined-only", binary]).splitlines()
    rows = []
    for line in lines:
        fields = line.split()
        if len(fields) < 3 or fields[1] not in ("T", "t"):
            continue
        address = int(fields[2], 16)
        if lo <= address < hi:
            raw = fields[0]
            # Mach-O's platform underscore is outside the Rust mangling.
            demangle = raw[1:] if sys.platform == "darwin" else raw
            rows.append({"raw": raw, "input": demangle, "address": address})
    assert rows, f"{binary}: no text symbols; PERRY_KEEP_SYMBOLS must be effective"
    result = subprocess.run([demangler, "--format=rust"],
                            input="\n".join(r["input"] for r in rows)+"\n",
                            text=True, capture_output=True, check=True)
    names = result.stdout.splitlines()
    assert len(names) == len(rows), "demangler lost symbols"
    addresses = sorted({r["address"] for r in rows} | {hi})
    spans = {a: b-a for a,b in zip(addresses, addresses[1:])}
    for row, name in zip(rows, names):
        row["name"] = canonical(name)
        row["bytes"] = spans[row["address"]]
    return rows, hi-lo


def defining_path(name):
    """The symbol's own path: generic arguments are where the compiler happened
    to instantiate it, not what it is, so they are dropped. A trait impl's
    leading '<Type as Trait>' keeps Type and Trait."""
    out, depth = [], 0
    for index, char in enumerate(name):
        if char == "<" and index == 0:
            continue
        if char == "<":
            depth += 1
        elif char == ">":
            depth = max(depth-1, 0)
        elif depth == 0:
            out.append(char)
    return "".join(out)


def matches(symbol, fixture):
    # Match the defining implementation, not the types it was instantiated with:
    # a collector generic over a diagnostic closure is collector code, and a
    # diagnostic generic over a collector type is still a diagnostic.
    name = defining_path(symbol["name"])
    if any(name.startswith(prefix) for prefix in fixture["prefixes"]):
        return True
    # A diagnostic does not stop being diagnostic when moved into a collector
    # module. Match implementation identifiers independently of that module.
    # Restrict this extra rule to runtime GC, not unrelated libraries' verifiers.
    if not name.startswith("perry_runtime::gc::"):
        return False
    identifiers = re.findall(r"[A-Za-z_][A-Za-z_0-9]*", name)
    return any(fnmatch.fnmatchcase(identifier, pattern)
               for identifier in identifiers
               for pattern in fixture.get("implementations", []))


def compile_witness(args, name, env, extra=""):
    work = args.output / name
    work.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(FIXTURES / (name+".ts"), work / "main.ts")
    shutil.copyfile(FIXTURES / "value.json", work / "value.json")
    binary = work / "app"
    if name == "node_api_host":
        package = work / "node_modules/hws-addon"
        package.mkdir(parents=True, exist_ok=True)
        (work / "package.json").write_text(json.dumps({"private": True, "perry": {
            "compilePackages": ["hws-addon"], "allow": {"compilePackages": ["hws-addon"]},
            "nativeAddons": ["hws-addon"]}}))
        (package / "package.json").write_text('{"name":"hws-addon","version":"1.0.0","main":"index.js"}')
        (package / "index.js").write_text('module.exports = require("./addon.node");\n')
        cmd = [tool("clang"), "-shared", "-fPIC",
               ROOT / "crates/perry/tests/fixtures/node_api_host/addon.c", "-o", package / "addon.node"]
        if sys.platform == "darwin":
            cmd += ["-undefined", "dynamic_lookup"]
        checked(cmd)
    if name == "dyn_eval_without_intl":
        (work / "package.json").write_text(json.dumps({"private": True, "perry": {"dynamicCode": {"exclude": [
            "intl", "temporal", "diagnostics", "ipc", "http2", "node-test"]}}}))
    # A second question about the same program is linked again: the log names its objects.
    compile_env = {**env, "PERRY_KEEP_SYMBOLS": "1", "PERRY_NO_LINK_CACHE": "1"}
    if extra:
        compile_env["PERRY_EXTRA_LINK_ARGS"] = extra
    result = run([args.perry, "compile", work/"main.ts", "--no-cache",
                  "--keep-intermediates", "-v", "-o", binary], cwd=work, env=compile_env, timeout=600)
    log = result.stdout + result.stderr
    (work / ("why-live.log" if extra else "compile.log")).write_bytes(log)
    if result.returncode:
        raise RuntimeError(f"{name}: compile exited {result.returncode}; {work}/compile.log\n"
                           + log.decode(errors="replace")[-3000:])
    assert b"using proven tiny program:" not in log, f"{name}: tiny path invalidates this gate"
    expected_archive = str(Path(env["PERRY_RUNTIME_DIR"])/"libperry_runtime.a").encode()
    assert expected_archive in log, f"{name}: compile did not link the pinned runtime archive"
    installs = re.findall(rb"runtime installs: ([^\r\n]*)", log)
    assert len(installs) == 1, f"{name}: missing selected runtime install evidence"
    selected = set(installs[0].decode().split(", ")) - {""}
    assert "js_runtime_install_compiled" not in selected, "full installs invalidate absence check"
    stdlib_installs = re.findall(rb"stdlib installs: ([^\r\n]*)", log)
    assert len(stdlib_installs) <= 1, f"{name}: duplicate stdlib install evidence"
    if stdlib_installs:
        selected.update(set(stdlib_installs[0].decode().split(", ")) - {""})
        assert "js_stdlib_install_compiled" not in selected, "full stdlib installs invalidate absence check"
        expected_stdlib = str(Path(env["PERRY_RUNTIME_DIR"])/"libperry_stdlib.a").encode()
        assert expected_stdlib in log, f"{name}: did not link the pinned stdlib archive"
    # Native-module installs are calls in the compiler's program objects,
    # rather than in its runtime feature object. Read their undefined symbols
    # from exactly the kept objects named by the actual link invocation. Archive
    # references cannot count as program selection or exempt leaked code.
    links = re.findall(rb"^\[link\] invoking: ([^\r\n]*)", log, re.M)
    assert len(links) == 1, f"{name}: missing unique link command"
    objects = [Path(word) for word in shlex.split(links[0].decode()) if word.endswith(".o")]
    assert objects and all(p.is_file() for p in objects), f"{name}: compiler did not keep its program objects"
    undefined = checked([tool("llvm-nm"), "--undefined-only", "--format=posix", *objects])
    native_hooks = native_install_hooks()
    for row in undefined.splitlines():
        fields = row.split()
        if len(fields) >= 2 and fields[1] == "U":
            symbol = fields[0][1:] if sys.platform == "darwin" else fields[0]
            if symbol in native_hooks:
                selected.add(symbol)
    return binary, selected, log


def why_live(args, name, symbol, env, demangler):
    raw = symbol["raw"]
    if sys.platform == "darwin":
        # Apple's final symbol table drops LTO's .llvm.<id> suffix. why_live
        # needs the input atom spelling, not that renamed output symbol.
        for filename in ("libperry_runtime.a", "libperry_stdlib.a"):
            archive = Path(env["PERRY_RUNTIME_DIR"])/filename
            if not archive.is_file():
                continue
            listing = checked([tool("llvm-nm"), "--format=posix", "--defined-only", archive])
            candidates = [line.split()[0] for line in listing.splitlines()
                          if line.split() and line.split()[0].startswith(raw+".llvm.")]
            if candidates:
                raw = candidates[0]
                break
        flags = f"-Wl,-why_live,{raw}"
    else:
        flags = f"-fuse-ld=lld -Wl,--why-live={raw}"
    symbol["linker_raw"] = raw
    _, _, log = compile_witness(args, name, env, flags)
    # Keep the full build log on disk, but report only the linker's chain.
    text = log.decode(errors="replace")
    pattern = (r"(?m)^"+re.escape(raw)+r" from .*(?:\n +.*)*"
               if sys.platform == "darwin" else r"(?m)^live symbol:.*(?:\n>>>.*)*")
    found = re.search(pattern, text)
    assert found, "linker returned no why-live chain; see why-live.log"
    chain = found[0] + "\n"
    if sys.platform == "darwin":
        chain = re.sub(r"(?<!\w)_(?=_(?:ZN|R))", "", chain)
    result = subprocess.run([demangler, "--format=rust"], input=chain.encode(),
                            capture_output=True, check=True)
    output = result.stdout.decode(errors="replace")
    (args.output/name/"why-live.demangled.log").write_text(output)
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--perry", default=os.environ.get("PERRY_BIN", ROOT/"target/release/perry"))
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--record-known-failures", action="store_true")
    parser.add_argument("--witness", action="append", help="run only named witnesses for diagnostics; CI omits this")
    parser.add_argument("--base-perry", type=Path, help="compiler built from the base commit: hello .text and the symbols it links beyond base are recorded as a measurement, not a rule")
    parser.add_argument("--negative-only", action="store_true", help="diagnostic/sabotage arm; CI always runs all positives")
    args = parser.parse_args()
    args.perry = str(Path(args.perry).resolve())
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=True)
    started = time.monotonic()
    fixtures = inventory()
    nm, demangler = tool("llvm-nm"), tool("llvm-cxxfilt")
    node_version = checked(["node", "--version"]).strip()
    assert node_version == "v"+(ROOT/".node-version").read_text().strip(), f"wrong Node oracle {node_version}"
    key = f"{sys.platform}-{platform.machine().lower()}"
    known_path = FIXTURES / "known-failing" / (key+".json")
    known = json.loads(known_path.read_text()) if known_path.exists() else {"lane": "HWS2", "symbols": {}}
    assert known["lane"] == "HWS2", "unknown exception owner"
    assert set(known["symbols"]) <= {n for n,f in fixtures.items() if not f["companion"]}, "exceptions for removed subsystem rules"
    env = dict(os.environ)
    env["PATH"] = str(Path(nm).parent) + os.pathsep + env.get("PATH", "")
    env.setdefault("PERRY_RUNTIME_DIR", str(Path(args.perry).parent))
    report = {"platform": key, "node": node_version, "witnesses": {}, "subsystems": {}, "failures": []}
    exceptions = {}
    names = list(NEGATIVES) + ([] if args.negative_only else list(fixtures))
    if args.witness:
        assert set(args.witness) <= set(names), f"unknown witnesses: {set(args.witness) - set(names)}"
        names = list(dict.fromkeys(args.witness))
    for name in names:
        try:
            binary, selected, _ = compile_witness(args, name, env)
            options = witness_options(FIXTURES / (name+".ts"))
            witness_argv = options["argv"]
            oracle_source = args.output/name/"main.ts"
            if options["node"]:
                oracle_source = args.output/name/options["node"]
                shutil.copyfile(FIXTURES/options["node"], oracle_source)
            oracle = run_witness(["node", oracle_source, *witness_argv], cwd=binary.parent, options=options)
            actual = run_witness([binary, *witness_argv], cwd=binary.parent, options=options)
            (binary.parent/"node.stdout").write_bytes(oracle.stdout)
            (binary.parent/"native.stdout").write_bytes(actual.stdout)
            (binary.parent/"node.stderr").write_bytes(oracle.stderr)
            (binary.parent/"native.stderr").write_bytes(actual.stderr)
            assert oracle.returncode == 0, f"{name}: Node oracle failed: {oracle.stderr.decode(errors='replace')}"
            assert (actual.returncode, actual.stdout) == (oracle.returncode, oracle.stdout), (
                f"{name}: Node parity failed: native exit={actual.returncode}, "
                f"stdout={actual.stdout!r}, expected={oracle.stdout!r}; stderr={actual.stderr[-1000:]!r}")
            syms, text = symbols(binary, nm, demangler)
            absence = re.search(r"^// HWS absent: (.+)$", (FIXTURES/(name+".ts")).read_text(), re.M)
            if absence:
                prefixes = absence[1].split("|")
                assert all(prefixes), f"{name}: empty absence prefix"
                forbidden = [symbol for symbol in syms if matches(symbol, {"prefixes": prefixes})]
                if forbidden:
                    edge = why_live(args, name, next((symbol for symbol in forbidden if symbol["name"] == "js_nm_install_fs"), max(forbidden, key=lambda symbol: symbol["bytes"])), env, demangler)
                    report["failures"].append(f"{name}: forbidden export dependency: {forbidden[0]['name']}")
                    report.setdefault("export_absence", {})[name] = {"symbols": [symbol["name"] for symbol in forbidden], "why_live": edge}
                    print(f"FAIL {name}: forbidden export dependency\n{edge}", flush=True)
            report["witnesses"][name] = {"text_bytes": text, "binary_bytes": binary.stat().st_size,
                                          "installs": sorted(selected), "parity": True}
            if name not in NEGATIVES:
                fixture = fixtures[name]
                assert any(matches(s, fixture) and s["name"] != fixture["hook"] for s in syms), f"{name}: positive linked no matching symbols"
                if fixture["hook"].startswith("js_"):
                    assert fixture["hook"] in selected, f"{name}: positive did not install {fixture['hook']}"
            else:
                candidates = (((n,f) for n,f in fixtures.items() if not f["companion"]) if NEGATIVES[name] is None else
                              [(subsystem, fixtures[subsystem]) for subsystem in NEGATIVES[name]])
                for subsystem, fixture in candidates:
                    hit = [s for s in syms if matches(s, fixture)]
                    installed = fixture["hook"] in selected
                    forced_absent = name != "hello"
                    checked_absence = not installed or forced_absent
                    observed = sorted({s["name"] for s in hit}) if checked_absence else []
                    allowed = known["symbols"].get(subsystem, [])
                    new = sorted(set(observed)-set(allowed))
                    failure = checked_absence and (bool(new) or (forced_absent and installed))
                    stale = checked_absence and bool(allowed) and not observed
                    row = {"hook": fixture["hook"], "installed": installed, "linked": bool(hit),
                           "bytes": sum({s["address"]:s["bytes"] for s in hit}.values()),
                           "symbols": len(observed), "new_symbols": new,
                           "status": "FAIL" if failure else "installed" if installed else "HWS2" if observed else "absent"}
                    if name == "hello":
                        report["subsystems"][subsystem] = row
                    else:
                        report.setdefault("negative_witnesses", {}).setdefault(name, {})[subsystem] = row
                        if name in ("without_math", "without_regex"):
                            report["math_negative" if name == "without_math" else "regex_negative"] = row
                    if observed:
                        exceptions[subsystem] = observed
                    if hit and checked_absence and (args.record_known_failures or failure):
                        largest = max(hit, key=lambda s:s["bytes"])
                        row["largest"] = largest
                        row["why_live"] = why_live(args, name, largest, env, demangler)
                        # Retain a separate chain per rule (the compile log is reused).
                        (args.output/f"why-{subsystem}.log").write_text(row["why_live"])
                        if failure and not args.record_known_failures:
                            print(f"FAIL {subsystem}: new linked symbols {new[:3]}; largest={largest['name']}\n{row['why_live']}", flush=True)
                    if failure and not args.record_known_failures:
                        reason = "negative witness selected a forbidden install" if forced_absent and installed else "uninstalled subsystem has new linked symbols"
                        report["failures"].append(f"{subsystem}: {reason}")
                    if stale and not args.record_known_failures:
                        report["failures"].append(f"{subsystem}: fixed; remove HWS2 exception to lock in absence")
            print(f"{name}: parity ok, text={text}, installs={len(selected)}", flush=True)
        except (AssertionError, RuntimeError, subprocess.SubprocessError) as error:
            report["failures"].append(str(error))
            print(f"FAIL {error}", flush=True)
    if args.record_known_failures and not report["failures"]:
        assert "hello" in report["witnesses"], "cannot record exceptions from a broken hello"
        known_path.parent.mkdir(parents=True, exist_ok=True)
        known_path.write_text(json.dumps({"lane":"HWS2", "symbols":exceptions}, indent=2, sort_keys=True)+"\n")
    if args.base_perry and "hello" in names and "hello" in report["witnesses"]:
        try:
            base_args = argparse.Namespace(perry=str(args.base_perry.resolve()), output=args.output/"base")
            base_env = {**env, "PERRY_RUNTIME_DIR": str(args.base_perry.resolve().parent)}
            base_binary, _, _ = compile_witness(base_args, "hello", base_env)
            lane_syms, lane_text = symbols(args.output/"hello"/"app", nm, demangler)
            base_syms, base_text = symbols(base_binary, nm, demangler)
            added = sorted({s["name"] for s in lane_syms} - {s["name"] for s in base_syms})
            report["hello_growth"] = {"base_text_bytes": base_text, "lane_text_bytes": lane_text, "new_symbols": added}
        except (AssertionError, RuntimeError, subprocess.SubprocessError) as error:
            report["failures"].append(str(error))
    report["elapsed_seconds"] = round(time.monotonic()-started, 2)
    (args.output/"report.json").write_text(json.dumps(report, indent=2, sort_keys=True)+"\n")
    print(f"HWS elapsed={report['elapsed_seconds']}s failures={len(report['failures'])}")
    return int(bool(report["failures"]))


if __name__ == "__main__":
    sys.exit(main())
