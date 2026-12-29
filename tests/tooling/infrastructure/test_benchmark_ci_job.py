"""The steps of the CI benchmark job, run in a clean checkout with a fake compiler."""
import json
import os
import re
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PROGRAM = "#!/bin/sh\necho ms:50\necho ok\n"
# The http case prints WRONG in place of "ok".
COMPILER = r"""#!/bin/sh
if [ "$1" = "--version" ]; then echo "perry 0"; exit 0; fi
text=ok
for a in "$@"; do case "$a" in */benchmarks/http/*) text='WRONG';; esac; done
while [ $# -gt 0 ]; do [ "$1" = "-o" ] && out="$2"; shift; done
printf '%s\n' '#!/bin/sh' 'echo ms:50' "printf '$text\\n'" > "$out"; chmod +x "$out"
"""


def steps():
    """The scripts of the job `benchmark` that call bench.py, in order."""
    text = (ROOT / ".github/workflows/compiler-runtime.yml").read_text(encoding="utf-8")
    job = re.split(r"(?m)^  (?=\S)", text.split("\n  benchmark:\n", 1)[1])[0]
    scripts = re.findall(r"(?m)^        run: \|-?\n((?:          .*\n|\s*\n)+)", job)
    return [textwrap.dedent(s) for s in scripts if "bench.py" in s]


def executable(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    path.chmod(0o755)


@unittest.skipIf(os.name == "nt", "the benchmark job runs on Linux and needs /usr/bin/time")
class BenchmarkJob(unittest.TestCase):
    def run_job(self, folder, baseline_ms, http="ok"):
        work = folder / "checkout"
        shutil.copytree(ROOT / "benchmarks", work / "benchmarks", ignore=shutil.ignore_patterns("node_modules", "gates", "__pycache__"))
        # One small program per subject, and a baseline with one of them.
        for subject in filter(Path.is_dir, (work / "benchmarks").iterdir()):
            for number, source in enumerate(sorted(subject.glob("*.ts"))):
                source.unlink() if number else source.write_text("", encoding="utf-8")
        name = "language/" + next((work / "benchmarks/language").glob("*.ts")).stem
        path = work / "benchmarks/baseline.json"
        baseline = json.loads(path.read_text(encoding="utf-8"))
        baseline["cases"] = {name: {"status": "ok", "perry": {"ms": baseline_ms, "rss_kb": 10**6}}}
        path.write_text(json.dumps(baseline), encoding="utf-8")
        # Without the counters of the machine: a sandbox refuses them.
        for tool in (work / "benchmarks").glob("*.py"):
            tool.write_text(tool.read_text(encoding="utf-8").replace("/usr/bin/time", str(folder / "bin/time")), encoding="utf-8")
        executable(folder / "bin/time", '#!/bin/sh\nshift\nexec "$@"\n')
        executable(work / "target/release/perry", COMPILER.replace("WRONG", http))
        for runtime in ("node", "bun"):
            executable(folder / "bin" / runtime, PROGRAM)
        env = {**os.environ, "PATH": f"{folder}/bin:{os.environ['PATH']}", "IS_RELEASE": "true",
               "GITHUB_OUTPUT": str(folder / "output"), "GITHUB_STEP_SUMMARY": str(folder / "summary.md")}
        env.pop("PERRY_BIN", None)
        scripts = steps()
        self.assertEqual(len(scripts), 2)
        # GitHub runs a step without `shell:` as `bash -e`.
        done = [subprocess.run(["bash", "-e", "-c", s], cwd=work, env=env, capture_output=True, text=True, errors="replace") for s in scripts]
        return done, (folder / "output").read_text(encoding="utf-8")

    def test_a_run_without_a_regression_passes(self):
        with tempfile.TemporaryDirectory() as folder:
            done, output = self.run_job(Path(folder), 100)
            self.assertEqual([d.returncode for d in done], [0, 0], done[-1].stderr)
            self.assertIn("status=improved", output)
            self.assertIn("| language/", (Path(folder) / "summary.md").read_text(encoding="utf-8"))

    def test_a_regression_stops_a_release(self):
        with tempfile.TemporaryDirectory() as folder:
            done, output = self.run_job(Path(folder), 10)
            self.assertIn("status=regression", output)
            self.assertEqual(done[-1].returncode, 1)
            self.assertIn("| language/", (Path(folder) / "summary.md").read_text(encoding="utf-8"))

    def test_a_wrong_output_outside_the_baseline_stops_a_release(self):
        for text in ("bad", r"\377"):
            with self.subTest(text), tempfile.TemporaryDirectory() as folder:
                done, output = self.run_job(Path(folder), 100, text)
                self.assertIn("status=invalid", output)
                self.assertEqual(done[-1].returncode, 1)


if __name__ == "__main__":
    unittest.main()
