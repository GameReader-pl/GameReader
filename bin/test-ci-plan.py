"""Regression cases for the PR checks required on main."""

import runpy
import unittest
from pathlib import Path

plan = runpy.run_path(str(Path(__file__).with_name("ci-plan.py")))["plan"]


class SelectionTests(unittest.TestCase):
    def test_pull_requests(self):
        cases = {
            ("README.md",): ("docs", False, False),
            ("docs/a file.MD", "crates/gr-update/AGENTS.md"): ("docs", False, False),
            ("CHANGELOG.md",): ("docs", False, True),
            ("src/app.css", "tests/frontend/ui.test.ts"): ("frontend", False, False),
            ("src/app.css", "CHANGELOG.md"): ("frontend", False, True),
            ("crates/gr-core/src/lib.rs", "README.md"): ("native", False, False),
            ("crates/gr-update/src/lib.rs",): ("full", True, True),
            (".github/workflows/ci.yml",): ("full", True, True),
            ("src/lib/bindings.ts",): ("full", False, False),
            ("src/app.css", "crates/gr-core/src/lib.rs"): ("full", False, False),
            ("Cargo.lock", "README.md"): ("full", True, True),
            ("unknown",): ("full", False, False),
            (): ("full", False, False),
        }
        for paths, result in cases.items():
            with self.subTest(paths=paths):
                self.assertEqual(plan("pull_request", paths=paths), result)

    def test_manual_and_release(self):
        self.assertEqual(plan("workflow_dispatch"), ("full", True, True))
        self.assertEqual(plan("push", "refs/tags/v2.1.1"), ("full", False, False))
        with self.assertRaises(SystemExit):
            plan("push", "refs/heads/main")


if __name__ == "__main__":
    unittest.main()
