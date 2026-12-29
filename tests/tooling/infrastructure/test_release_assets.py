"""Release asset regressions: exact npm bytes, complete sets and archive layout."""
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
import zipfile
from unittest.mock import patch

import yaml

ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location("select_assets", ROOT / "scripts/release/publish/select-target-assets.py")
assets = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(assets)
VERSION = "0.5.1665"
NAME = "@perryts/perry-target-wasm32-wasip2"


class ReleaseAssetTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.catalog = self.root / "catalog.json"
        self.catalog.write_text(json.dumps({"targets": ["wasm32-wasip2"], "ext": []}))
        self.packages = self.root / "packages"

    def pack(self, attempt, version=VERSION, payload=b"runtime", name=NAME, triple="wasm32-wasip2"):
        path = self.packages / attempt / f"{name[1:].replace('/', '-')}-{version}.tgz"
        path.parent.mkdir(parents=True, exist_ok=True)
        with tarfile.open(path, "w:gz") as archive:
            for name, content in {
                "package/package.json": json.dumps({"name": name, "version": version}).encode(),
                "package/target.json": json.dumps({"target_triple": triple, "perry_version": version}).encode(),
                "package/runtime.a": payload,
            }.items():
                member = tarfile.TarInfo(name)
                member.size = len(content)
                archive.addfile(member, io.BytesIO(content))
        return path

    def test_registry_selects_exact_bytes_across_attempts(self):
        self.pack("attempt-1", payload=b"unpublished rebuild")
        published = self.pack("attempt-2")
        sha = hashlib.sha1(published.read_bytes()).hexdigest()
        with patch.object(assets.subprocess, "check_output", return_value=json.dumps(sha)) as npm:
            rows = assets.select(self.packages, self.catalog, VERSION, True)
        self.assertEqual(rows[0][0], str(published.resolve()))
        self.assertIn(f"{NAME}@{VERSION}", npm.call_args.args[0])

    @unittest.skipIf(os.name == "nt", "runs the shell steps of a Linux or macOS runner")
    def test_signing_step_expects_the_packed_version(self):
        workflow = yaml.safe_load((ROOT / ".github/workflows/release-packages.yml").read_text())
        step = next(step for step in workflow["jobs"]["publish-assets"]["steps"]
                    if "sign-target-assets.sh" in step.get("run", ""))
        work = self.root / "checkout"
        script = work / "scripts/release/publish/sign-target-assets.sh"
        script.parent.mkdir(parents=True)
        script.write_text('printf %s "$RELEASE_VERSION" > signed-version\n')
        (work / "npm-targets").mkdir()
        git = work / "bin/git"
        git.parent.mkdir()
        git.write_text("#!/bin/sh\necho built\n")
        git.chmod(0o755)
        for mode, release in (("nightly", f"{VERSION}-20261229-r542a1-g26c7f7af"), ("cut-release", VERSION),
                              ("republish", VERSION)):
            with self.subTest(mode=mode):
                result = subprocess.run(["bash", "-e", "-c", step["run"]], cwd=work, capture_output=True, text=True,
                    env=dict(os.environ, PATH=str(git.parent) + os.pathsep + os.environ["PATH"], MODE=mode,
                             RELEASE_VERSION=release, VERIFY_NPM="false", PACKAGE_SHA="built", PACKAGE_REF="built"))
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual((work / "signed-version").read_text(), VERSION)

    @unittest.skipIf(os.name == "nt", "runs the shell steps of a Linux or macOS runner")
    def test_recovery_downloads_duplicate_named_artifacts_by_id(self):
        workflow = yaml.safe_load((ROOT / ".github/workflows/release-packages.yml").read_text())
        job = workflow["jobs"]["recover-npm-artifacts"]
        self.assertFalse(job["strategy"].get("fail-fast", True))
        download = next(step for step in job["steps"] if step.get("name") == "Download one npm publication attempt")
        old = self.pack("attempt-1", payload=b"unpublished bytes")
        published = self.pack("attempt-2")
        fixtures = {}
        for artifact_id, tgz in ((101, old), (102, published)):
            archive = self.root / f"{artifact_id}.zip"
            with zipfile.ZipFile(archive, "w") as bundle:
                bundle.write(tgz, f"perry-target-wasm32-wasip2/{tgz.name}")
            fixtures[str(artifact_id)] = {"name": "npm-target-ext-packages", "zip": str(archive)}
        fixture_file = self.root / "artifacts.json"
        fixture_file.write_text(json.dumps(fixtures))
        bin_dir = self.root / "bin"
        bin_dir.mkdir()
        gh = bin_dir / "gh"
        # Only direct ID downloads work: no name-based listing can hide the
        # older artifact, and each response carries its own publication bytes.
        gh.write_text('''#!/usr/bin/env python3
import json, os, pathlib, sys
fixtures = json.loads(pathlib.Path(os.environ["FIXTURE_ARTIFACTS"]).read_text())
args = sys.argv[1:]
if len(args) != 2 or args[0] != "api":
    sys.exit("expected REST artifact ZIP download")
for artifact_id, fixture in fixtures.items():
    if args[1] == "repos/test/repo/actions/artifacts/" + artifact_id + "/zip":
        sys.stdout.buffer.write(pathlib.Path(fixture["zip"]).read_bytes())
        break
else:
    sys.exit("unexpected artifact endpoint")
''')
        gh.chmod(0o755)
        downloads = self.root / "downloads"
        for artifact_id in fixtures:
            work = downloads / artifact_id
            work.mkdir(parents=True)
            result = subprocess.run(["bash", "-euo", "pipefail", "-c", download["run"]], cwd=work,
                env=dict(os.environ, PATH=str(bin_dir) + os.pathsep + os.environ["PATH"],
                         FIXTURE_ARTIFACTS=str(fixture_file), ARTIFACT_ID=artifact_id,
                         REPO="test/repo", RUNNER_TEMP=str(work)), capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(len(list(work.rglob("*.tgz"))), 1)
            self.assertEqual(list(work.glob("*.zip")), [])
        sha = hashlib.sha1(published.read_bytes()).hexdigest()
        with patch.object(assets.subprocess, "check_output", return_value=json.dumps(sha)):
            rows = assets.select(downloads, self.catalog, VERSION, True)
        self.assertEqual(Path(rows[0][0]).read_bytes(), published.read_bytes())
        self.assertIn("102", Path(rows[0][0]).parts)

    def test_modified_bytes_are_refused(self):
        packed = self.pack("attempt-1")
        sha = hashlib.sha1(packed.read_bytes()).hexdigest()
        with packed.open("ab") as stream:
            stream.write(b"tampered")
        with patch.object(assets.subprocess, "check_output", return_value=json.dumps(sha)):
            with self.assertRaisesRegex(ValueError, "no artifact matches public npm SHA-1"):
                assets.select(self.packages, self.catalog, VERSION, True)

    def test_missing_package_and_wrong_version_are_refused(self):
        with self.assertRaisesRegex(ValueError, "missing packed package"):
            assets.select(self.packages, self.catalog, VERSION, False)
        self.pack("attempt-1", version="0.5.1664")
        with self.assertRaisesRegex(ValueError, "version does not match"):
            assets.select(self.packages, self.catalog, VERSION, False)

    @unittest.skipIf(os.name == "nt", "runs the shell steps of a Linux or macOS runner")
    def test_signing_extracts_the_archive_writers_member(self):
        self.catalog.write_text(json.dumps({"targets": ["wasm32-wasip2"], "ext": [], "ui": ["x86_64-unknown-linux-gnu"]}))
        self.pack("attempt-1")
        self.pack("attempt-1", name="@perryts/perry-ui-x86_64-unknown-linux-gnu", triple="x86_64-unknown-linux-gnu")
        # A fixture signer avoids secrets; this tests the real shell boundary.
        signer = self.root / "perry"
        signer.write_text('#!/bin/sh\nprintf \'{"kind":"%s"}\\n\' "$3"\n')
        signer.chmod(0o755)
        staging = self.root / "staging"
        staging.mkdir()
        signer.rename(staging / "perry")
        env = dict(os.environ, PACKAGED_TRIPLES=str(self.catalog), REPO="PerryTS/perry", TAG=f"v{VERSION}",
                   PERRY_CLI_UPDATE_SIGNING_KEY="throwaway", PERRY_CLI_UPDATE_KEY_ID="test",
                   RUNNER_TEMP=str(self.root), VERIFY_NPM="false", RELEASE_VERSION=VERSION)
        # The workflow's `-C host-staging .` layout stores ./perry; older tags store perry.
        for layout, members in (("current", ["-C", str(staging), "."]), ("older", ["-C", str(staging), "perry"])):
            with self.subTest(layout=layout):
                archive = self.root / f"host-{layout}.tar.gz"
                subprocess.run(["tar", "czf", str(archive), *members], check=True)
                out = self.root / f"out-{layout}"
                result = subprocess.run(["bash", "scripts/release/publish/sign-target-assets.sh", str(archive),
                                         str(self.packages), str(out)], cwd=ROOT, env=env, capture_output=True, text=True)
                self.assertEqual(result.returncode, 0, result.stderr)
                manifest = out / f"perry-target-wasm32-wasip2-{VERSION}.tgz.update.json"
                self.assertEqual(json.loads(manifest.read_text()), {"kind": "--artifact"})
                ui = out / f"perry-ui-x86_64-unknown-linux-gnu-{VERSION}.tgz.update.json"
                self.assertEqual(json.loads(ui.read_text()), {"kind": "--ui"})


if __name__ == "__main__":
    unittest.main()
