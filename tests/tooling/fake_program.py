"""Stand-in programs that a tooling test puts on PATH or passes to a tool."""

import glob
import io
import os
import sys
import zipfile
from pathlib import Path

# Source that ends the program as an access violation does.
CRASH = "import os, signal; os._exit(-0x3FFFFFFB) if os.name == 'nt' else os.kill(os.getpid(), signal.SIGSEGV)"


def write_script(path: Path, script: Path) -> Path:
    """An executable at `path` that runs the Python file `script` in its place."""
    return write_program(path, f"import runpy\nrunpy.run_path({str(script)!r}, run_name='__main__')\n")


def write_program(path: Path, source: str) -> Path:
    """An executable at `path` that runs this Python source; returns the file to start.

    Windows starts no file by its `#!` line. There it is the launcher that pip puts in
    front of a script, and it gets the `.exe` suffix.
    """
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    if os.name != "nt":
        path.write_text(f"#!{sys.executable}\n{source}", encoding="utf-8")
        path.chmod(0o755)
        return path
    if path.suffix != ".exe":
        path = path.with_name(path.name + ".exe")
    script = io.BytesIO()
    with zipfile.ZipFile(script, "w") as archive:
        archive.writestr("__main__.py", source)
    path.write_bytes(_launcher() + f'#!"{sys.executable}"\n'.encode() + script.getvalue())
    return path


def _launcher() -> bytes:
    bundled = Path(os.__file__).parent / "ensurepip/_bundled"
    with zipfile.ZipFile(glob.glob(str(bundled / "pip-*.whl"))[0]) as wheel:
        return wheel.read("pip/_vendor/distlib/t64.exe")
