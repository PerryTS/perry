"""Regression coverage for the per-PR cargo-test package selection."""
import contextlib
import io
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[3] / "scripts/ci"
sys.path.insert(0, str(SCRIPTS))
import ci_test_scope as scope


def package(name, *dependencies):
    return {
        "name": name,
        "manifest_path": f"/workspace/crates/{name}/Cargo.toml",
        "dependencies": [{"name": dep, "kind": None} for dep in dependencies],
    }


class CargoTestScopeTests(unittest.TestCase):
    def setUp(self):
        self.metadata = {"packages": [
            package("perry-runtime"),
            package("perry-stdlib", "perry-runtime"),
            package("perry-stdlib-static", "perry-stdlib"),
            package("perry-ffi", "perry-runtime"),
            package("perry", "perry-ffi"),
            package("perry-ext-net", "perry-runtime", "perry-stdlib"),
            package("perry-parser"),
            package("perry-wpfacts"),
            package("perry-component-host"),
        ]}

    def selected(self, *paths, full=False, shard=None):
        output = io.StringIO()
        argv = ["ci_test_scope.py"] + (["--full"] if full else [])
        if shard:
            argv += ["--shard", shard]
        with patch.object(scope, "_load_metadata", return_value=self.metadata), \
                patch.object(sys, "argv", argv), \
                patch.object(sys, "stdin", io.StringIO("\n".join(paths))), \
                contextlib.redirect_stdout(output):
            self.assertEqual(scope.main(), 0)
        return set(output.getvalue().splitlines())

    def test_unit_shards_cover_each_selected_package_once(self):
        for path in ("rust-toolchain.toml", "crates/perry-runtime/src/lib.rs"):
            with self.subTest(path=path):
                shards = ("runtime", "compiler", "libraries", "analysis", "extensions", "components", "stdlib")
                parts = {name: self.selected(path, shard=name) for name in shards}
                self.assertEqual(parts["runtime"], {"perry-runtime"})
                self.assertIn("perry", parts["compiler"])
                self.assertIn("perry-stdlib", parts["stdlib"])
                if path == "rust-toolchain.toml":
                    self.assertIn("perry-ext-net", parts["extensions"])
                    self.assertIn("perry-wpfacts", parts["analysis"])
                    self.assertIn("perry-component-host", parts["components"])
                    self.assertIn("perry-parser", parts["libraries"])
                self.assertCountEqual([p for part in parts.values() for p in part], self.selected(path))
        with self.assertRaises(SystemExit):
            self.selected("rust-toolchain.toml", shard="typo")

    def test_library_target_detection(self):
        for kind in ("lib", "rlib", "staticlib", "dylib", "cdylib", "proc-macro",
                     "bin", "test", "example", "bench", "custom-build"):
            with self.subTest(kind=kind):
                md = {"packages": [{"name": "subject", "targets": [{"kind": [kind]}]}]}
                with patch.object(scope, "_load_metadata", return_value=md), \
                        patch.object(sys, "stdin", io.StringIO("subject\n")):
                    expected = 0 if kind in {
                        "lib", "rlib", "staticlib", "dylib", "cdylib", "proc-macro"
                    } else 1
                    self.assertEqual(scope._has_lib_mode(), expected)

    def test_unit_targets_share_one_metadata_read(self):
        packages = [package(name) for name in ("driver", "library", "empty", "outside")]
        with tempfile.TemporaryDirectory() as tmp:
            for p in packages:
                root = Path(tmp) / p["name"]
                (root / "src").mkdir(parents=True)
                p["manifest_path"] = str(root / "Cargo.toml")
                p["targets"] = [{"kind": ["bin" if p["name"] == "driver" else "rlib"]}]
                if p["name"] != "empty":
                    (root / "src/lib.rs").write_text("#[test] fn unit() {}\n")
            output = io.StringIO()
            with patch.object(scope, "_load_metadata", return_value={"packages": packages}) as load, \
                    patch.object(sys, "argv", ["ci_test_scope.py", "--with-tests", "--targets"]), \
                    patch.object(sys, "stdin", io.StringIO("driver\nlibrary\nempty\n")), \
                    contextlib.redirect_stdout(output):
                self.assertEqual(scope.main(), 0)
            load.assert_called_once()
            self.assertEqual(output.getvalue(), "driver --bins\nlibrary --lib --bins\n")

    def test_runtime_changes_run_stdlib_tests(self):
        for path in ("arena/block.rs", "gc/roots.rs", "closure/mod.rs",
                     "event_pump.rs", "promise.rs"):
            with self.subTest(path=path):
                selected = self.selected(f"crates/perry-runtime/src/{path}")
                self.assertIn("perry-stdlib", selected)
                self.assertIn("perry-runtime", selected)
                self.assertIn("perry", selected)
                self.assertNotIn("perry-ext-net", selected)
                self.assertNotIn("perry-parser", selected)

    def test_stdlib_direct_change_selects_stdlib_and_driver(self):
        selected = self.selected("crates/perry-stdlib/src/common/async_bridge.rs")
        self.assertIn("perry-stdlib", selected)
        self.assertIn("perry", selected)
        self.assertNotIn("perry-ext-net", selected)

    def test_extension_direct_change_is_still_selected(self):
        self.assertEqual(self.selected("crates/perry-ext-net/src/lib.rs"),
                         {"perry-ext-net", "perry"})

    def test_unrelated_change_does_not_run_stdlib(self):
        self.assertEqual(self.selected("crates/perry-parser/src/lib.rs"),
                         {"perry-parser"})

    def test_metadata_only_selects_nothing(self):
        self.assertEqual(self.selected("Cargo.toml", "Cargo.lock", "CLAUDE.md"), set())

    def test_full_and_unknown_paths_still_include_extensions(self):
        expected = {p["name"] for p in self.metadata["packages"]} - scope.EXCLUDED
        self.assertEqual(self.selected(full=True), expected)
        self.assertEqual(self.selected("rust-toolchain.toml"), expected)


if __name__ == "__main__":
    unittest.main()
