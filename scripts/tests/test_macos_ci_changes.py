"""macOS CI runs on pull requests unless every change is platform-neutral."""

from __future__ import annotations

import contextlib
import io
import os
import re
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import mock

from scripts import macos_ci_changes

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
PLATFORM_CODE = re.compile(
    r"\btarget_(os|arch|family|vendor|endian)\b"
    r"|\bcfg(_attr)?!?\([^]]*\b(unix|windows)\b"
    r"|\bstd::(fs|io|os|process)\b"
    r"|\b(fs|io|os|process)::"
    r"|\b(libc|objc2\w*|wgpu|winit|rfd|arboard|tempfile|rustix)\b\s*::"
    r"|\bunsafe\s+(fn|impl|extern)\b|\bunsafe\s*\{"
)

WORKFLOWS = REPOSITORY_ROOT / ".github" / "workflows"
PERMISSION = re.compile(r"(?m)^      ([\w-]+): (read|write)$")


def workflow_jobs(name: str) -> dict[str, str]:
    text = (WORKFLOWS / name).read_text(encoding="utf-8")
    body = text.split("\njobs:\n", 1)[1]
    parts = re.split(r"(?m)^  ([a-z0-9-]+):$", body)
    return dict(zip(parts[1::2], parts[2::2], strict=True))


class MacosCiChangesTests(unittest.TestCase):
    def test_documentation_and_neutral_modules_skip(self) -> None:
        paths = [
            "README.md",
            "CHANGELOG.md",
            "docs/DESIGN.md",
            "docs/releases/v0.8.14.md",
            ".github/ISSUE_TEMPLATE/bug_report.yml",
            "scripts/tests/test_documentation.py",
            "crates/viewr/src/crop.rs",
        ]
        self.assertEqual(macos_ci_changes.macos_relevant_paths(paths), [])

    def test_platform_build_and_unknown_paths_run(self) -> None:
        paths = [
            ".github/workflows/ci.yml",
            "Cargo.toml",
            "Cargo.lock",
            "crates/viewr/Cargo.toml",
            "crates/viewr/build.rs",
            "rust-toolchain.toml",
            ".cargo/audit.toml",
            "install.sh",
            "install.ps1",
            ".github/dependabot.yml",
            "packaging/macos/Info.plist",
            "scripts/release_artifact.py",
            "scripts/macos_ci_changes.py",
            "vendor/jxl-render/src/lib.rs",
            "crates/viewr-decode/src/main.rs",
            "crates/viewr/src/app.rs",
            "crates/viewr/src/gpu.rs",
            "crates/viewr/src/new_module.rs",
            "fuzz/README.md.bak",
            "docs/macOS-notes.md",
            "docs/Darwin.md",
            "docs/apple.md",
            "docs/metal.md",
        ]
        self.assertEqual(macos_ci_changes.macos_relevant_paths(paths), paths)

    def test_neutral_files_exist_and_stay_platform_neutral(self) -> None:
        for relative in sorted(macos_ci_changes.NEUTRAL_FILES):
            with self.subTest(path=relative):
                self.assertTrue((REPOSITORY_ROOT / relative).is_file())
        for relative in sorted(macos_ci_changes.NEUTRAL_MODULES):
            source = (REPOSITORY_ROOT / relative).read_text(encoding="utf-8")
            with self.subTest(path=relative):
                found = PLATFORM_CODE.search(source)
                self.assertIsNone(
                    found,
                    f"{relative} now has platform code; remove it from NEUTRAL_MODULES",
                )
        self.assertIsNotNone(
            PLATFORM_CODE.search(
                (REPOSITORY_ROOT / "crates/viewr/src/macos.rs").read_text(
                    encoding="utf-8"
                )
            )
        )

    def run_main(self, paths: list[str]) -> str:
        with TemporaryDirectory() as directory:
            output = Path(directory) / "output"
            with (
                mock.patch.object(
                    macos_ci_changes, "changed_paths", return_value=paths
                ),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(macos_ci_changes.main(["--output", str(output)]), 0)
            return output.read_text(encoding="utf-8")

    def test_decision_output(self) -> None:
        self.assertEqual(self.run_main(["docs/DESIGN.md"]), "macos=false\n")
        self.assertEqual(
            self.run_main(["docs/DESIGN.md", "Cargo.lock"]), "macos=true\n"
        )
        self.assertEqual(self.run_main([]), "macos=true\n")

    def test_changed_paths_reads_the_merge_commit(self) -> None:
        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith("GIT_")
        }
        env["GIT_CONFIG_NOSYSTEM"] = "1"
        identity = (
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.git/no-hooks",
        )
        with (
            TemporaryDirectory() as directory,
            mock.patch.dict(os.environ, env, clear=True),
        ):
            root = Path(directory)

            def git(*args: str) -> None:
                subprocess.run(
                    ["git", *identity, *args],
                    cwd=root,
                    check=True,
                    capture_output=True,
                )

            git("init", "-q", "-b", "main")
            (root / "old.rs").write_text("fn main() {}\n", encoding="utf-8")
            git("add", ".")
            git("commit", "-q", "-m", "base")
            with self.assertRaises(subprocess.CalledProcessError):
                macos_ci_changes.changed_paths(root)

            git("checkout", "-q", "-b", "change")
            git("mv", "old.rs", "new.md")
            git("commit", "-q", "-m", "rename")
            git("checkout", "-q", "main")
            (root / "Cargo.lock").write_text("base\n", encoding="utf-8")
            git("add", ".")
            git("commit", "-q", "-m", "later base")
            git("merge", "-q", "--no-ff", "-m", "merge", "change")

            self.assertEqual(
                sorted(macos_ci_changes.changed_paths(root)), ["new.md", "old.rs"]
            )


class MacosCiWorkflowTests(unittest.TestCase):
    def setUp(self) -> None:
        self.workflow = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8")
        self.jobs = workflow_jobs("ci.yml")

    def gate(self, job_id: str) -> str:
        found = re.search(r"(?m)^    if: >-\n((?:      .*\n)+)", self.jobs[job_id])
        self.assertIsNotNone(found, job_id)
        assert found is not None
        return " ".join(found.group(1).split())

    def test_both_macos_jobs_share_a_fail_closed_gate(self) -> None:
        expected = (
            "!cancelled() && "
            "(github.event_name != 'schedule' || "
            "github.event.schedule == '30 10 * * *') && "
            "(github.event_name != 'pull_request' || "
            "needs.changes.result != 'success' || "
            "needs.changes.outputs.macos != 'false')"
        )
        for job_id in ("quality-macos", "update-from-v074-macos"):
            self.assertIn("    needs: changes\n", self.jobs[job_id])
            self.assertIn("    runs-on: macos-latest\n", self.jobs[job_id])
            self.assertEqual(self.gate(job_id), expected)
        dependents = [
            job for job, body in self.jobs.items() if "needs: changes" in body
        ]
        self.assertEqual(dependents, ["quality-macos", "update-from-v074-macos"])

    def test_detection_job_runs_only_for_pull_requests(self) -> None:
        changes = self.jobs["changes"]
        self.assertIn("    if: github.event_name == 'pull_request'\n", changes)
        self.assertIn("fetch-depth: 2", changes)
        self.assertIn("macos: ${{ steps.decide.outputs.macos }}", changes)
        self.assertIn(
            'python3 -B scripts/macos_ci_changes.py --output "$GITHUB_OUTPUT"', changes
        )
        triggers = self.workflow.split("\njobs:\n", 1)[0]
        self.assertIn('cron: "30 10 * * *"', triggers)
        self.assertNotIn("paths", triggers)

    def test_release_caller_grants_every_nested_permission(self) -> None:
        granted = set(PERMISSION.findall(workflow_jobs("release.yml")["quality"]))
        nested = set(PERMISSION.findall(self.workflow))
        self.assertTrue(nested)
        self.assertEqual(nested - granted, set())

    def test_macos_quality_keeps_every_shared_step(self) -> None:
        shared = self.jobs["quality"]
        macos = self.jobs["quality-macos"]
        for command in (
            "run: rustup show",
            "run: python -B -m unittest discover -s scripts/tests -v",
            "run: cargo fmt --all -- --check",
            "run: cargo clippy --workspace --all-targets --locked -- -D warnings",
            "run: cargo test --workspace --all-targets --locked",
            "run: cargo test --workspace --doc --locked",
            "run: cargo build --workspace --all-targets --locked",
        ):
            self.assertIn(command, shared)
            self.assertIn(command, macos)
        self.assertIn("sh -n install.sh", macos)
        self.assertIn(
            "run: bash scripts/build-macos-sandboxed-app.sh target/debug", macos
        )


if __name__ == "__main__":
    unittest.main()
