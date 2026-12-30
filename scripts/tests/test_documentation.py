"""Repository documentation contract tests."""

from __future__ import annotations

import re
import subprocess
import unittest
from pathlib import Path
from urllib.parse import unquote

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
MARKDOWN_LINK = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")


class DocumentationTests(unittest.TestCase):
    """Keep canonical local links valid on case-sensitive public checkouts."""

    @staticmethod
    def canonical_markdown_files() -> list[Path]:
        roots = [
            *REPOSITORY_ROOT.glob("*.md"),
            *(REPOSITORY_ROOT / "docs").glob("*.md"),
            *(REPOSITORY_ROOT / ".github").glob("*.md"),
        ]
        return sorted(path for path in roots if path.is_file())

    @staticmethod
    def has_exact_case(path: Path) -> bool:
        relative = path.relative_to(REPOSITORY_ROOT)
        current = REPOSITORY_ROOT
        for part in relative.parts:
            matches = [entry.name for entry in current.iterdir() if entry.name == part]
            if matches != [part]:
                return False
            current /= part
        return True

    def test_local_markdown_links_resolve_with_exact_case(self) -> None:
        failures: list[str] = []
        for document in self.canonical_markdown_files():
            contents = document.read_text(encoding="utf-8")
            for raw_target in MARKDOWN_LINK.findall(contents):
                target = raw_target.strip()
                if target.startswith("<") and ">" in target:
                    target = target[1 : target.index(">")]
                else:
                    target = target.split(maxsplit=1)[0]
                target = unquote(target.split("#", 1)[0])
                if not target or "://" in target or target.startswith("mailto:"):
                    continue
                resolved = (document.parent / target).resolve()
                try:
                    resolved.relative_to(REPOSITORY_ROOT)
                except ValueError:
                    failures.append(
                        f"{document}: link escapes the repository: {target}"
                    )
                    continue
                if not resolved.is_file():
                    failures.append(f"{document}: missing local link target: {target}")
                elif not self.has_exact_case(resolved):
                    failures.append(
                        f"{document}: link has incorrect filename case: {target}"
                    )
        self.assertEqual(failures, [], "\n" + "\n".join(failures))

    def test_public_release_state_is_consistent(self) -> None:
        requirements = {
            ".github/ISSUE_TEMPLATE/bug_report.yml": ("0.8.15 or commit SHA",),
            "README.md": (
                "v0.8.15 is the preview described here",
                "checksummed and",
                "attested",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/INSTALL.md": (
                "v0.8.15 is the preview described here",
                "checksummed",
                "manifest-verified",
                "attested",
                "not Authenticode-signed",
                "ID-signed or notarized",
            ),
            "docs/ROADMAP.md": (
                "Published install target | Immutable [v0.8.15]",
                "Public foundation, released",
                "immutable checksummed archives",
                "attestations",
                "explicit unsigned-preview limits",
            ),
            "docs/PUBLISHING.md": (
                "v0.8.15 is public, immutable, checksummed, and attested",
                "explicitly unsigned pre-1.0 preview",
            ),
            "docs/releases/v0.1.0.md": (
                "The first public preview of viewr",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "Known issues in this release",
            ),
            "docs/releases/v0.1.1.md": (
                "A patch release over the first public preview",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.1.2.md": (
                "A patch release over [v0.1.1]",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.1.3.md": (
                "A patch release over [v0.1.2]",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.1.4.md": (
                "A patch release over [v0.1.3]",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.1.5.md": (
                "A patch release over [v0.1.4]",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.2.0.md": (
                "reliability architecture",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.3.0.md": (
                "display-correct SDR",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.4.0.md": (
                "file-coherence",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.5.0.md": (
                "format-contract",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
            ),
            "docs/releases/v0.6.0.md": (
                "integrated product-quality beta",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "security controls to launch viewr",
                "product-quality matrix was not completed for",
            ),
            "docs/releases/v0.6.1.md": (
                "shipped-feedback patch",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "representative-hardware product-quality matrix is still incomplete",
            ),
            "docs/releases/v0.6.2.md": (
                "shipped-feedback patch",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "representative-hardware product-quality matrix is still incomplete",
            ),
            "docs/releases/v0.6.3.md": (
                "shipped-feedback patch",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "representative-hardware product-quality matrix is still incomplete",
            ),
            "docs/releases/v0.6.4.md": (
                "shipped-feedback patch",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "representative-hardware product-quality matrix is still incomplete",
            ),
            "docs/releases/v0.6.5.md": (
                "shipped-feedback patch",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "representative-hardware product-quality matrix is still incomplete",
            ),
            "docs/releases/v0.7.0.md": (
                "accessibility and collage preview",
                "GitHub build-provenance attestation",
                "not Authenticode-signed",
                "notarized",
                "representative-hardware matrix",
            ),
            "docs/releases/v0.7.1.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.2.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.3.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.4.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.5.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.6.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.7.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.8.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.9.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.10.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.7.11.md": (
                "patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.0.md": (
                "release-readiness beta over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.1.md": (
                "security, two-up compare, and quality patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.2.md": (
                "security, concurrency, compare-accessibility, and quality patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.3.md": (
                "security, reliability, accessibility, localization, and quality patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.15.md": (
                "RUSTSEC-2026-0740",
                "zbus 6.11.0",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.14.md": (
                "Volume-local Trash",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.13.md": (
                "Linux accessibility",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.12.md": (
                "printable area",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.11.md": (
                "XMP rating parsing",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.10.md": (
                "Ranged embedded RAW preview IPC",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.9.md": (
                "RAW+JPEG pair culling",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.8.md": (
                "Linux ARM64 builds and releases",
                "GitHub build-provenance",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.7.md": (
                "Expanded camera RAW previews",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.6.md": (
                "File > Print",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.5.md": (
                "installed macOS command",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "docs/releases/v0.8.4.md": (
                "security, reliability, accessibility, localization, and quality patch over",
                "GitHub build-provenance attestations",
                "not Authenticode-signed",
                "notarized",
                "Representative-hardware",
            ),
            "CHANGELOG.md": (
                "## 0.8.15 - 2026-12-30",
                "## 0.8.14 - 2026-12-28",
                "## 0.8.13 - 2026-12-27",
                "## 0.8.12 - 2026-12-26",
                "## 0.8.11 - 2026-12-26",
                "## 0.8.10 - 2026-12-26",
                "## 0.8.9 - 2026-12-25",
                "## 0.8.8 - 2026-12-25",
                "## 0.8.7 - 2026-12-21",
                "## 0.8.6 - 2026-12-21",
                "## 0.8.5 - 2026-12-17",
                "## 0.8.4 - 2026-12-15",
                "## 0.8.3 - 2026-12-15",
                "## 0.8.2 - 2026-12-15",
                "## 0.8.1 - 2026-12-08",
                "## 0.8.0 - 2026-12-07",
                "## 0.7.11 - 2026-12-02",
                "## 0.7.10 - 2026-12-01",
                "## 0.7.9 - 2026-11-27",
                "## 0.7.8 - 2026-11-16",
                "## 0.7.7 - 2026-11-01",
                "## 0.7.6 - 2026-10-24",
                "## 0.7.5 - 2026-10-21",
                "## 0.7.4 - 2026-10-03",
                "## 0.7.3 - 2026-10-03",
                "## 0.7.2 - 2026-09-29",
                "## 0.7.1 - 2026-09-28",
                "## 0.7.0 - 2026-09-28",
                "## 0.6.5 - 2026-09-25",
                "## 0.6.4 - 2026-09-24",
                "## 0.6.3 - 2026-09-09",
                "## 0.6.2 - 2026-09-09",
                "## 0.6.1 - 2026-09-02",
                "## 0.6.0 - 2026-08-29",
                "## 0.5.0 - 2026-08-20",
                "## 0.4.0 - 2026-08-19",
                "## 0.3.0 - 2026-08-19",
                "## 0.2.0 - 2026-08-18",
                "## 0.1.5 - 2026-08-17",
                "## 0.1.4 - 2026-08-17",
                "## 0.1.3 - 2026-08-16",
                "## 0.1.2 - 2026-08-15",
                "## 0.1.1 - 2026-08-15",
                "## 0.1.0 - 2026-07-31",
                "first unsigned pre-1.0 release",
            ),
        }
        contents: dict[str, str] = {}
        for relative_path, required_phrases in requirements.items():
            document = REPOSITORY_ROOT / relative_path
            contents[relative_path] = document.read_text(encoding="utf-8")
            for phrase in required_phrases:
                with self.subTest(document=relative_path, phrase=phrase):
                    self.assertIn(phrase, contents[relative_path])

        combined = "\n".join(contents.values()).casefold()
        stale_claims = (
            "no public github release exists",
            "build from source today",
            "become active with the first tagged release",
            "planned first portable archives",
        )
        for stale_claim in stale_claims:
            with self.subTest(stale_claim=stale_claim):
                self.assertNotIn(stale_claim, combined)

    def test_readme_keeps_published_preview_separate_from_main(self) -> None:
        readme = (REPOSITORY_ROOT / "README.md").read_text(encoding="utf-8")
        roadmap = (REPOSITORY_ROOT / "docs/ROADMAP.md").read_text(encoding="utf-8")
        publishing = (REPOSITORY_ROOT / "docs/PUBLISHING.md").read_text(
            encoding="utf-8"
        )
        sandbox = (REPOSITORY_ROOT / "docs/SANDBOX_PLAN.md").read_text(encoding="utf-8")
        index = (REPOSITORY_ROOT / "docs/README.md").read_text(encoding="utf-8")
        self.assertIn("v0.8.15 is the preview described here", readme)
        self.assertIn("v0.8.15 is the current preview", readme)
        self.assertNotIn("/releases/download/v0.8.14/", readme)
        self.assertNotIn("/releases/download/v0.8.13/", readme)
        self.assertNotIn("/releases/download/v0.8.12/", readme)
        self.assertNotIn("/releases/download/v0.8.11/", readme)
        self.assertNotIn("/releases/download/v0.8.10/", readme)
        self.assertNotIn("/releases/download/v0.8.9/", readme)
        self.assertNotIn("/releases/download/v0.8.8/", readme)
        self.assertNotIn("/releases/download/v0.8.7/", readme)
        self.assertNotIn("/releases/download/v0.8.6/", readme)
        self.assertNotIn("/releases/download/v0.8.5/", readme)
        self.assertNotIn("/releases/download/v0.8.4/", readme)
        self.assertNotIn("/releases/download/v0.8.3/", readme)
        self.assertNotIn("/releases/download/v0.8.2/", readme)
        self.assertNotIn("/releases/download/v0.8.1/", readme)
        self.assertNotIn("/releases/download/v0.8.0/", readme)
        self.assertNotIn("/releases/download/v0.7.11/", readme)
        self.assertNotIn("/releases/download/v0.7.10/", readme)
        self.assertNotIn("/releases/download/v0.7.9/", readme)
        self.assertIn("https://github.com/blisspixel/viewr/issues/185", readme)
        self.assertIn("measured GLIBC floor is 2.39", readme)
        self.assertNotIn("not in the v0.7.8 archives", readme)
        self.assertNotIn("under Unreleased in", readme)
        self.assertNotIn("/releases/download/v0.7.8/", readme)
        for closed in ("issues/224", "issues/225", "issues/226"):
            self.assertNotIn(closed, readme)
        self.assertNotIn(
            "Behavior on main since that tag is [Unreleased](../CHANGELOG.md)",
            roadmap,
        )
        self.assertIn(
            "Viewing and Linux-archive patch   [released, acceptance rows open]",
            roadmap,
        )
        self.assertIn(
            "Composed-language patch           [released, acceptance rows open]",
            roadmap,
        )
        self.assertIn(
            "Failed-open patch                 [released, acceptance rows open]",
            roadmap,
        )
        self.assertIn(
            "Release-readiness beta            [released, acceptance rows open]",
            roadmap,
        )
        self.assertIn(
            "Security and compare patch        [released, acceptance rows open]",
            roadmap,
        )
        self.assertIn(
            "Security, concurrency, QoL patch  [released, acceptance rows open]",
            roadmap,
        )
        self.assertIn(
            "Security, a11y, l10n, QoL patch   [released, acceptance rows open]",
            roadmap,
        )
        self.assertNotIn("`0.8.7`, verified candidate and tag-ready", publishing)
        self.assertNotIn("`0.8.8`, verified candidate and tag-ready", publishing)
        self.assertNotIn("`0.8.9`, verified candidate and tag-ready", publishing)
        self.assertNotIn("`0.8.10`, verified candidate and tag-ready", publishing)
        self.assertIn(
            "`0.8.10`, the published ranged RAW IPC, witness, DCF Adobe RGB, opacity, directory watch, reduced preview upgrade, Print soft-proofing, and RAW+JPEG pair redirect hardening update",
            publishing,
        )
        self.assertNotIn("`0.8.11`, verified candidate and tag-ready", publishing)
        self.assertNotIn("`0.8.12`, verified candidate and tag-ready", publishing)
        self.assertNotIn("`0.8.13`, verified candidate and tag-ready", publishing)
        self.assertNotIn("`0.8.14`, verified candidate and tag-ready", publishing)
        self.assertNotIn("`0.8.15`, verified candidate and tag-ready", publishing)
        self.assertIn("`0.8.15`, published D-Bus and viewer patch", publishing)
        self.assertIn("Tag release run 52814447095", publishing)
        self.assertIn(
            "79c40be0e521990c3f706311a3f1895616798267",
            publishing,
        )
        self.assertIn(
            "f6567e00b2bf50699f65f544ecdfe7db69224c32164612c69b75af8888d3f756",
            publishing,
        )
        self.assertIn(
            "b05ca9fa4301430fe92c148aa4eec39434899dd4e7a2cb31cdd437fea46c2f7e",
            publishing,
        )
        self.assertIn(
            "844fb755dd6a640787ac26b690e1640a56be5bade556fefc2c08a6a4ee14f526",
            publishing,
        )
        self.assertIn(
            "0f04e8b67077ed6ac02ccf77e4226d1c0556c7dfa0fdfcbc2ef8a2aff49d2367",
            publishing,
        )
        self.assertIn(
            "ee12db2b29a77b42bf05d23127fc267a4476cb5c6d6f2a16376892d801816337",
            publishing,
        )
        self.assertIn("candidate run 52806010924", publishing)
        self.assertIn(
            "60643f1173c82a5377de452443735e1952407868",
            publishing,
        )
        self.assertIn(
            "b04b9b4ff519e7dcdde68ea3d579437eed1a4ded6593f9c1e06ebfcbcb3c7e4e",
            publishing,
        )
        self.assertIn(
            "16bea13e0f6c26a1359d1e5ae47840849addcda48c3b0caf27705284d5aa8b7f",
            publishing,
        )
        self.assertIn(
            "d903cfaafae0ac8bb79d64f38e57c31fcc7ed0bb44dd5dffd43cf07a19ccc33e",
            publishing,
        )
        self.assertIn(
            "39b630d928e013fa127a0ab982408b000f65660ad40d16e7ddeac68c743b6411",
            publishing,
        )
        self.assertIn(
            "ec68a3268a63818a18709d361cb59a16e551754e96723fd936cad69a1efa82f8",
            publishing,
        )
        self.assertIn(
            "da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6",
            publishing,
        )
        self.assertIn("`0.8.14`, published Trash and print patch", publishing)
        self.assertIn("`0.8.13`, published D-Bus and display patch", publishing)
        self.assertIn("`0.8.12`, published culling and print patch", publishing)
        self.assertIn(
            "`0.8.11`, the published XMP ratings, installers, updater, ZIP verification, crop/edit/heal/print, handle-relative commits, GPU RGBA16F, loupe, X11 ICC, and Compare-upgrade hardening update",
            publishing,
        )
        self.assertIn("candidate run 52058502956", publishing)
        self.assertIn(
            "d7b4787a6e80761b7ba653786a3219a26087cf23",
            publishing,
        )
        self.assertIn(
            "30c7358d62589d007adb8d1964f273361dcb8328f52847065cc0947b64a3c3b9",
            publishing,
        )
        self.assertIn(
            "1aeeafc9e6716cc2757abc034b3b18b346f440069f2cfe8f1f5c6f93fa0c9ed1",
            publishing,
        )
        self.assertIn(
            "4da1fc8c0f36074d45b0cda27225ec4cc8b32f1cd4786cefca52fc9db92f1c34",
            publishing,
        )
        self.assertIn(
            "b7d50fc9f5e1248da53a0b4f072a0ebdfa2f30aa2584009da0dc45b0e059724b",
            publishing,
        )
        self.assertIn(
            "405844388992b07b0c3d0edcd96d99d8bf239ad381849e495d465221f7324569",
            publishing,
        )
        self.assertIn(
            "da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6",
            publishing,
        )
        self.assertIn("candidate run 52402457278", publishing)
        self.assertIn(
            "4fbcbbf47e1aec65901706c31cb5e73f6e81e3c8",
            publishing,
        )
        self.assertIn(
            "2338fb2754a8c3a4c4dc4d1e80e158eb2de5df4ba02309758586102380533f9e",
            publishing,
        )
        self.assertIn(
            "fe944d70929938b72db9af41a54b2444e6e81eb90e443a71026e5ed0c7394110",
            publishing,
        )
        self.assertIn(
            "a4b70bc948b41e6aa73cbbf85691ed56cc5adcff4edbeaf471654f07b5b2cbdf",
            publishing,
        )
        self.assertIn(
            "64ed6bd57b97da87cbeda03b41dd54b3bdfb69dbdd0da41cd37667794a4831bf",
            publishing,
        )
        self.assertIn(
            "5459741b2f095a1258380af580627d216a08e99b42d663adea963de490dfc67c",
            publishing,
        )
        self.assertIn(
            "da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6",
            publishing,
        )
        self.assertIn("candidate run 52201956629", publishing)
        self.assertIn(
            "b22d9d3ab50d9ebbc5dc46d9865e051640a5d560",
            publishing,
        )
        self.assertIn(
            "ef72a4eaa9202652925565ead1d928dc111d6393e4047076e65373ba7ade0b5d",
            publishing,
        )
        self.assertIn(
            "615caef5da0c7e4ce47247a1b192aa8f76b99cb415e162d54089704543a44185",
            publishing,
        )
        self.assertIn(
            "2e2fc559f86452b9e5cf89205c118c8ef4e91ddb43fef3d6cd6e2f59f516da4a",
            publishing,
        )
        self.assertIn(
            "334e5fc56091c29c6f61c2e8b6b0e7de41e797c6ce1be005416cf4635a18e9da",
            publishing,
        )
        self.assertIn(
            "c3e4d0ae525c72be19c191484a4c5cc274891e96a71c466d3a8bfac02f933139",
            publishing,
        )
        self.assertIn(
            "da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6",
            publishing,
        )
        self.assertIn("Tag release run 52416731197", publishing)
        self.assertIn(
            "492bb0b2f03de4def78f7c93268c7ca04e150550",
            publishing,
        )
        self.assertIn(
            "84add27ef57f38f9ef08713533a999f9ec40d6e7b484fa5de4e8dc8914b11784",
            publishing,
        )
        self.assertIn(
            "5f49dd399a4ba1451f03619dfa58975db61ec7a965a12fda16ef94d38216b0ea",
            publishing,
        )
        self.assertIn(
            "e4a9c103c5ca05f77b5545c0baa3a7d1155f9ed516a7671a56b285263e4078c9",
            publishing,
        )
        self.assertIn(
            "2620b95a44bd14c22e7f3939960d04444a7b3beed6ee4fc0f91d74c870c6d38c",
            publishing,
        )
        self.assertIn(
            "ff8659982008bacd86c72019af7df918dc8389309d53b4d42518c23c92ae2ce9",
            publishing,
        )
        self.assertIn("Tag release run 52216769012", publishing)
        self.assertIn(
            "4b7a6b81bc35fca0594e8c30d98429f6164aa9b0",
            publishing,
        )
        self.assertIn(
            "37d66b9f79b782faaffcf2a2374c7d03bda511528bb31ab31856cd9833e91ad2",
            publishing,
        )
        self.assertIn(
            "164050960541a14c844d7df70ffa0cbf05549ae5648ed789ed4b62bfd108d7ae",
            publishing,
        )
        self.assertIn(
            "6676515f43bc5ed96e63d4a48760371b519c1bddf726494fcf2280470fa02708",
            publishing,
        )
        self.assertIn(
            "fed8c120252ea6be0b9586752d1703a66e0fdd17ac3dae5b1a3830589115425b",
            publishing,
        )
        self.assertIn(
            "f3a60e90fbe870a592b69ca596deaf90cda5091642c6d7f945d78bbcb41df2a9",
            publishing,
        )
        self.assertIn("Tag release run 52074512375", publishing)
        self.assertIn(
            "09babb2949339f46b3ecb74bcd718c17d5b43429",
            publishing,
        )
        self.assertIn(
            "0b4c23494fd7d4c8de078a2bb7d56107b7ed2c10f6d6c0744f20e1d29e11114f",
            publishing,
        )
        self.assertIn(
            "4467fd883984f089f5b1f1c75addb4921eed8b50413ccb47b782c06215677bbc",
            publishing,
        )
        self.assertIn(
            "e194deabf6b6f078334085fdb7039df1fa0aa221a915b3e36f3ef65132dd67e9",
            publishing,
        )
        self.assertIn(
            "de812c260e436bd9035c1c9f5e61b9cd928b28ca877cdca75ba6c631fece6e57",
            publishing,
        )
        self.assertIn(
            "5e0303ba789bfd32282264d467733a819edc223fedd24ee5b28c3bbfc7ac6218",
            publishing,
        )
        self.assertIn("Tag release run 51999063566", publishing)
        self.assertIn(
            "8eabdea75b0c95d98b196d3107d9d8f7d82b105281521148799f0b7c71605789",
            publishing,
        )
        self.assertIn(
            "1407a74d481a89b66e28bcaf92a1cacdc1aa0b43634b0ae87812294bd06cdb1d",
            publishing,
        )
        self.assertIn(
            "bfeb23eeb68e3ca9a3628595a2027e53d2a59bc208e1167a732a7076ebcc1544",
            publishing,
        )
        self.assertIn(
            "c23c833abb7b9ec4ce87678708da9ce294742fefbd9c2f741e1c3e606265b311",
            publishing,
        )
        self.assertIn(
            "45ad8aa01db2a93f7d560fa84e7b9e21735f7d3123eb04249061deb00f6955ee",
            publishing,
        )
        self.assertIn("candidate run 51976303760", publishing)
        self.assertIn(
            "0bed4da10c2100034a5f2508509df0912648f650551d6ac14530d34d7d97debd",
            publishing,
        )
        self.assertIn(
            "0d28bc71c807695035b06a547fdbfcc01579905264ed6bb0797fd3d5af402cc6",
            publishing,
        )
        self.assertIn(
            "d910504e3b5e360f96775987084734e64ab0f1422d098838bfedc3f5d5bc0683",
            publishing,
        )
        self.assertIn(
            "6afeb80f63e53a1dfcb11c377e9c58dc2ba73f211ecc5858bbc30c414a6a9098",
            publishing,
        )
        self.assertIn(
            "b3d60039f04721fc29f77e92e04f1603e000e765797186bedeb88ac822e0e1d9",
            publishing,
        )
        self.assertIn("Tag release run 51919888693", publishing)
        self.assertIn(
            "1e8f33c62cc9d3452304ac59c6747fc557b27e9de62ae3ab30fab308735025ed",
            publishing,
        )
        self.assertIn(
            "1221cab05b429a32d58bd5a1440b2c7712aa731850b8e12a2a55458f89502f59",
            publishing,
        )
        self.assertIn(
            "b39bec79298fee78cc9a3e9227a9908a0dd15fb6a590044d8ccc24c815312a25",
            publishing,
        )
        self.assertIn(
            "fb118de30b7897228a8de1744244cc73c5cd3e0d33bb66209537cc18232979cd",
            publishing,
        )
        self.assertIn(
            "328d3184e5c8a773e34282e1363c4d4dcd5b4df12633ff90a0a3c1db61d6fbf5",
            publishing,
        )
        self.assertIn("candidate run 51910657944", publishing)
        self.assertIn(
            "41806b2a1ab67a0496b57e8d9f82841de0e46e172c4380077f1e0fc4979ab252",
            publishing,
        )
        self.assertIn(
            "76e0a607cdecf4792070fd89e71dd269ebfa6247084b28e5193f99fbd7bd2d16",
            publishing,
        )
        self.assertIn(
            "117be58e1570427fbdf714fce6f8044e78e68bc517209d54ced3959634642cd7",
            publishing,
        )
        self.assertIn(
            "5f69a33057b5e5279835b0949619433e0713def45a3ee4ecd819dca1209229c2",
            publishing,
        )
        self.assertIn(
            "20e61839f4ba9a68c6c9cb080b0265c17fef04443dd968f0b4df38961f447ba7",
            publishing,
        )
        self.assertIn("Tag release run 51864202509", publishing)
        self.assertIn(
            "1414edb881196cf9934f6857196d6f3e836f446489e2040d38629e2b822cd867",
            publishing,
        )
        self.assertIn(
            "11dccb3d24c0ceaf622f4e986d8e513fb3fd2a7a8cf5e8f8aa5fa189a2ce9f5d",
            publishing,
        )
        self.assertIn(
            "ad1edaf5aec9816e350e2da86b0f5f20ddcc76397f7d57f19491b3095a045d0a",
            publishing,
        )
        self.assertIn(
            "a359c88c7cde6514ae75f7a3df07963f4963385a708a8e42743f18c17ef3fa82",
            publishing,
        )
        self.assertIn(
            "1d89f1e914a300a6b67f93a8e490f76675b8e50c7ba5788d14be1b3a7867bfd8",
            publishing,
        )
        self.assertIn("candidate run 51843074841", publishing)
        self.assertIn(
            "950ad5bab10b9248a48fc0e1a04d572b4a73e5d59b53e2a4084e7c3a0bd87520",
            publishing,
        )
        self.assertIn(
            "9bd7337d7fd874e7ef4738984e7072004f643debe6b1786b6025dbb3dd924e69",
            publishing,
        )
        self.assertIn(
            "59f7b3388c39705f1a1f32b463e730320559b9f5c516531c2ffd6d5ac08a533e",
            publishing,
        )
        self.assertIn(
            "215b9ed710dde924992e4d63803a0262f50db328d596182030acb84f79db3785",
            publishing,
        )
        self.assertIn(
            "b965a9396c704aea97791112c4ec46ff45fa3b7f6a615852e8599fe49eb936cb",
            publishing,
        )
        self.assertIn("Tag release run 51749346263", publishing)
        self.assertIn(
            "adad56fe57d805d89bf5918433362a57d6453df9c74ca66e9f8d023f7da1c870",
            publishing,
        )
        self.assertIn(
            "bc7d102a06e1e8ba94ab6b95f5549ee196abaf1debf1e1f2ad9353bdb9146676",
            publishing,
        )
        self.assertIn(
            "16ea236443efc1b476ba04307928727a34589d9076430cfed58c1a11161db233",
            publishing,
        )
        self.assertIn(
            "33673bb10769c95f05db851bd54ca2972e2d33f1c6859644f2534c0b7e2aa287",
            publishing,
        )
        self.assertIn(
            "4c7162b3474212d6028aecc353dbcfdaa9d482dfe6bc6679d72324dd51112cd6",
            publishing,
        )
        self.assertIn("candidate run 51739159438", publishing)
        self.assertIn(
            "18f11275bd6709686dc61f54bcfc07fc28110d632cd66224e1f3f4d1ba391bcb",
            publishing,
        )
        self.assertIn(
            "b8ac347324af1464d71f6f072423a6ac3d7f2b8015240be420d273c80e2360b7",
            publishing,
        )
        self.assertIn(
            "39e8c1de3ad917079a3db355ca24d8cc36e0f4d58a81d27a8a43c0743d2a0b74",
            publishing,
        )
        self.assertIn(
            "88ba3e38ebc7c765d2ea74a0fac84eeca3edf8268b906004d0f2d4577c16bdee",
            publishing,
        )
        self.assertIn(
            "e22b2ec816e2578b32b79b6b96bbad1388fb8c902cfae64d074826d54767f7fd",
            publishing,
        )
        self.assertIn("Tag release run 50975954730", publishing)
        self.assertIn(
            "38dd0dc2cf4132d10577bf3a38ce19903e97d9d3eb5b75bdc6205b5092ff9280",
            publishing,
        )
        self.assertIn(
            "c6e7d3f26aa95cda287b28a53a0c52ba113badd61104a21cb73f37a588c4757a",
            publishing,
        )
        self.assertIn(
            "d8d4d099ec8bcbe01a7a8c5b4032877a1063b39d1b016c1d9f5bf021dd5d7084",
            publishing,
        )
        self.assertIn(
            "69fc1eb61bdf195913bdc49165033e0b90ecc1d625773e2ab264e8fa3a6d37f5",
            publishing,
        )
        self.assertNotIn("`0.8.6`, verified candidate and tag-ready", publishing)
        self.assertIn("candidate run 50967141310", publishing)
        self.assertIn(
            "cace73f920ef66047ce7b3b719f09fae43e54069ef7b2e58d9b5d4c3821eebd9",
            publishing,
        )
        self.assertIn(
            "9a8706f055bbab452e3a241c632d48e89592f53496fcd469557d5c6871a7dd6c",
            publishing,
        )
        self.assertIn(
            "6cde8516fb3a9ca451083a1a7b944d3b2c41b82baa39fe52ab3a2e887a42f3a9",
            publishing,
        )
        self.assertIn(
            "3306d29aa7e88dc276c51a2a36d2e00f4605651bb8146b865fad50e1ca6df629",
            publishing,
        )
        self.assertNotIn("`0.8.5`, verified candidate and tag-ready", publishing)
        self.assertIn("Tag release run 50914208448", publishing)
        self.assertIn(
            "6ea4e533baae840132807365ae7cfd6e58109dae2babd4b5be5acc3fc2862def",
            publishing,
        )
        self.assertIn(
            "1277a17ecd3180be905bd4afa5ca97cb6cce08266a33c5fc191a248b45e06ade",
            publishing,
        )
        self.assertIn(
            "a42de7734913ae930df0a2939c891a1cc0e651c85404a32a7f1317409476cf21",
            publishing,
        )
        self.assertIn(
            "688bd2122673d753a336bb6110cdaa95175847a0892cdb5294179df887aa2431",
            publishing,
        )
        self.assertNotIn("`0.8.5`, verified candidate and tag-ready", publishing)
        self.assertIn("candidate run 50902280328", publishing)
        self.assertIn(
            "308721a48d46d6b73c518a9471d496d5e84a7ec0302233152fce24c07c1ccf06",
            publishing,
        )
        self.assertIn(
            "fe5709b8d5834e97ac33a93f1512e03feb38a04dd553624ea9d7dcceea6fffa5",
            publishing,
        )
        self.assertIn(
            "8134eba4c14fb16896fca537c240731740c499f019f539c7d55936f7567f0ca8",
            publishing,
        )
        self.assertIn(
            "694353d134309af59eef15a46a732c7e6826fd0e8552f96833daf8dc2d9b8b78",
            publishing,
        )
        self.assertIn("Tag release run 50187734094", publishing)
        self.assertIn(
            "61953e7d3baa299b501116f2d2801eb73602dc56463fe925a7a590b4077b6c1e",
            publishing,
        )
        self.assertIn(
            "63125910de2ba6e602da8b0ee7019d25605e697c68f6aeed9e8942e08a238d1a",
            publishing,
        )
        self.assertIn(
            "fee18193706b981842b86dc7b05a565c3f1b28d04631ca826e4c0232b348a8d5",
            publishing,
        )
        self.assertIn(
            "5f691bbef9090af0ae68ed315fbd9d3c9b970b3032deebeddabf2240808a01e6",
            publishing,
        )
        self.assertNotIn("`0.8.4`, verified candidate and tag-ready", publishing)
        self.assertIn("candidate run 50179375186", publishing)
        self.assertIn(
            "016b9ea56e7561adf0d377f8cf23f26ab48da8aac1ac44eb509b1e5f01a2ba68",
            publishing,
        )
        self.assertIn(
            "1ad6066e9e8ffcac5ad61ed77ff72f98c52693651cce60fdb86a0075b63ba0db",
            publishing,
        )
        self.assertIn(
            "9a997dfeca5e659ef3af88264174fe79c332adb6d943df56876ba937f20561fb",
            publishing,
        )
        self.assertIn(
            "ac198d4399f522cff8f4ac698eedf0a36cd1f13ad6a10d28b2286b511d1e90e5",
            publishing,
        )
        self.assertIn(
            "da30ff646d030092c4f1e31ce28933ee1a25925e330b51ffd4fb1d9ddb83e2a6",
            publishing,
        )
        self.assertIn("candidate run 49668036546", publishing)
        self.assertIn("Tag release run 49680933426", publishing)
        self.assertIn(
            "1cf5bcdc5750475b71dd2948894bb23aeedc6918b5c299ac6162b1e4eb1d9c5a",
            publishing,
        )
        self.assertIn(
            "859368180c9f06fc2d9a0ecdf0eac9802cf6b3c8ff32cc571cb35418ede68f93",
            publishing,
        )
        self.assertNotIn("`0.8.3`, verified candidate and tag-ready", publishing)
        self.assertIn("candidate run 49557180436", publishing)
        self.assertIn("Tag release run 49567726072", publishing)
        self.assertIn(
            "33190ea4a0c14f44c359302340fee93ac9a73d782e5bf12c4436cd62d18e207b",
            publishing,
        )
        self.assertIn(
            "04f28a3d9b70024ba0f71902869400e7597e5f1b39035a1f3f63ab644fc3add5",
            publishing,
        )
        self.assertNotIn("`0.8.2`, verified candidate and tag-ready", publishing)
        self.assertIn("candidate run 49472677149", publishing)
        self.assertIn("Tag release run 49487355356", publishing)
        self.assertIn(
            "5020db9bc1b9ddae7aecc6d34e1f57e3e8dc7dffbed9d06381f60095240b097b",
            publishing,
        )
        self.assertIn(
            "bd2ce0b895da8d2be47116a005a3095658357bde8ce828201792233552b94836",
            publishing,
        )
        self.assertNotIn("`0.8.1`, verified candidate and tag-ready", publishing)
        self.assertIn("candidate run 48098010386", publishing)
        self.assertIn("Tag release run 48134207940", publishing)
        self.assertIn(
            "2fcbbfa19c71df124108ed80cc7b3e7a084419c76fadc31665d641b752a2ec84",
            publishing,
        )
        self.assertIn(
            "ad18060723670c3ece4b22b95bb6688000528e926d19738a793bd8baaf2864a5",
            publishing,
        )
        self.assertNotIn("`0.8.0`, verified candidate and tag-ready", publishing)
        self.assertIn("candidate run 47944252973", publishing)
        self.assertIn("Tag release run 47957603442", publishing)
        self.assertIn(
            "b960851d9475dfafbad79535e2e80c6a39caa39ace14f5e649db3e75d120beab",
            publishing,
        )
        self.assertIn(
            "1db6671b7e8f7b09659d63c2dd740356edb4dcab94357e996262c40ff403ab4d",
            publishing,
        )
        self.assertNotIn("`0.7.11`, verified candidate and tag-ready", publishing)
        self.assertIn(
            "7bb1ac28730b30ff6e431f51171d9477d3fa9720b1816ad19b8070427243fa1c",
            publishing,
        )
        self.assertIn("candidate run 46966947074", publishing)
        self.assertIn(
            "3e6c97192db3f6c3604a9f91809fe982844dd33b69cb5ad1fe0f271a4d56bbda",
            publishing,
        )
        self.assertNotIn(
            "5279cc3b386ee8ed627e443d70805a48af94edb68ac77b1eb9e2f5e684a34652",
            publishing,
        )
        self.assertNotIn("README and INSTALL stay on the published v0.7.10", publishing)
        self.assertNotIn("`0.7.10`, verified candidate and tag-ready", publishing)
        self.assertNotIn("README and INSTALL stay on the published v0.7.9", publishing)
        self.assertNotIn("`0.7.9`, verified candidate and tag-ready", publishing)
        self.assertNotIn("README and INSTALL stay on the published v0.7.8", publishing)
        self.assertIn("does not decode the sensor", sandbox)
        self.assertIn("Unreleased is the", index)
        self.assertIn("or a published preview", index)
        install = (REPOSITORY_ROOT / "docs/INSTALL.md").read_text(encoding="utf-8")
        self.assertIn(
            "The v0.8.15 tag is the published preview.",
            install,
        )
        self.assertIn("still needs glibc 2.43", install)
        self.assertEqual(install.count("/releases/download/v0.8.15/install."), 6)
        self.assertNotIn("/releases/download/v0.8.14/", install)
        self.assertNotIn("/releases/download/v0.8.13/", install)
        self.assertNotIn("/releases/download/v0.8.12/", install)
        self.assertNotIn("/releases/download/v0.8.11/", install)
        self.assertNotIn("/releases/download/v0.8.10/", install)
        self.assertNotIn("/releases/download/v0.8.9/", install)
        self.assertNotIn("/releases/download/v0.8.8/", install)
        self.assertNotIn("/releases/download/v0.8.7/", install)
        self.assertNotIn("/releases/download/v0.8.6/", install)
        self.assertNotIn("/releases/download/v0.8.5/", install)
        self.assertNotIn("/releases/download/v0.8.4/", install)
        self.assertNotIn("/releases/download/v0.8.3/", install)
        self.assertNotIn("/releases/download/v0.8.2/", install)
        self.assertNotIn("/releases/download/v0.8.1/", install)
        self.assertNotIn("/releases/download/v0.8.0/", install)
        self.assertNotIn("/releases/download/v0.7.11/", install)
        self.assertNotIn("/releases/download/v0.7.10/", install)
        self.assertNotIn("/releases/download/v0.7.9/", install)
        self.assertNotIn("/releases/download/v0.7.8/", install)

    def test_specialized_linux_jobs_pin_ubuntu_26_04(self) -> None:
        for relative in (
            ".github/workflows/ci.yml",
            ".github/workflows/dependabot-ci.yml",
        ):
            workflow = (REPOSITORY_ROOT / relative).read_text(encoding="utf-8")
            self.assertNotIn("ubuntu-24.04", workflow)
            self.assertEqual(workflow.count("runs-on: ubuntu-26.04"), 2)
            self.assertIn("libaom-dev aom-tools", workflow)
            self.assertIn("libdav1d-dev", workflow)
            self.assertIn("pkg-config --modversion x265", workflow)
            self.assertIn("VIEW_X265_VERSION=${version}", workflow)
            self.assertIn("unexpected x265 version", workflow)
            self.assertIn("key: c-decoder-policy-ubuntu-26.04", workflow)
            self.assertIn("env-vars: VIEW_X265_VERSION", workflow)
            self.assertNotIn("key: c-decoder-policy\n", workflow)
            self.assertIn("os: [ubuntu-latest, windows-latest]", workflow)
            self.assertIn("name: fmt / clippy / test (macos-latest)", workflow)
            self.assertIn("quality-macos:", workflow)
        architecture = (REPOSITORY_ROOT / "docs/ARCHITECTURE.md").read_text(
            encoding="utf-8"
        )
        performance = (REPOSITORY_ROOT / "docs/PERFORMANCE.md").read_text(
            encoding="utf-8"
        )
        seccomp = (REPOSITORY_ROOT / "packaging/linux/SECCOMP.md").read_text(
            encoding="utf-8"
        )
        wrapper = (REPOSITORY_ROOT / "crates/viewr-decode/Cargo.toml").read_text(
            encoding="utf-8"
        )
        self.assertIn("The quality matrix keeps `ubuntu-latest`.", architecture)
        self.assertIn("pinned to\n`ubuntu-26.04`.", architecture)
        self.assertIn(
            "The C-decoder cache key is\n`c-decoder-policy-ubuntu-26.04`",
            architecture,
        )
        self.assertIn("includes the installed x265 version", architecture)
        self.assertIn("`libaom-dev` imports\n`/usr/bin/aomdec`", architecture)
        self.assertIn("installs `aom-tools`", architecture)
        self.assertIn("Ubuntu 26.04 GUI performance job", performance)
        self.assertIn("runs on Ubuntu 26.04", seccomp)
        self.assertIn("libheif 1.21", seccomp)
        self.assertIn("Ubuntu 26.04, the pinned Linux C-decoder", wrapper)
        self.assertIn('features = ["v1_17"]', wrapper)
        self.assertIn(
            "The Linux release archive is built on `ubuntu-24.04`",
            architecture,
        )
        self.assertIn("now selects Ubuntu 26.04", architecture)
        self.assertNotIn("can still select Ubuntu 24.04", architecture)
        self.assertIn("refuses a higher", architecture)

    def test_linux_release_archive_builds_on_ubuntu_24_04(self) -> None:
        workflow = (REPOSITORY_ROOT / ".github/workflows/release.yml").read_text(
            encoding="utf-8"
        )
        self.assertIn(
            "- os: ubuntu-24.04\n            target: x86_64-unknown-linux-gnu",
            workflow,
        )
        self.assertIn(
            "- os: ubuntu-24.04-arm\n            target: aarch64-unknown-linux-gnu",
            workflow,
        )
        self.assertNotIn("ubuntu-26.04", workflow)
        self.assertNotIn(
            "- os: ubuntu-latest\n            target: x86_64-unknown-linux-gnu",
            workflow,
        )
        self.assertIn("scripts/linux_glibc_floor.py --maximum 2.39", workflow)
        self.assertIn('echo "VIEWR_LINUX_GLIBC_FLOOR=$floor"', workflow)
        self.assertIn("key: release-${{ matrix.os }}-${{ matrix.target }}", workflow)
        self.assertNotIn("key: release-${{ matrix.target }}\n", workflow)
        self.assertIn("- os: windows-latest", workflow)
        self.assertEqual(workflow.count("- os: macos-latest"), 2)

    def test_heic_121_does_not_claim_source_profile_passthrough(self) -> None:
        formats = (REPOSITORY_ROOT / "docs/FORMATS.md").read_text(encoding="utf-8")
        wrapper = (REPOSITORY_ROOT / "crates/viewr-decode/src/heic.rs").read_text(
            encoding="utf-8"
        )
        self.assertIn(
            "libheif 1.21 reports decoding-options version 8\n"
            "  and has no source-profile passthrough field.",
            formats,
        )
        self.assertNotIn("preserves source NCLX when running", formats)
        self.assertNotIn(
            "request source-profile preservation when it runs with libheif 1.21",
            wrapper,
        )
        self.assertIn(
            "Source-profile\n// passthrough is the version-10 field.",
            wrapper,
        )

    def test_quality_commands_match_the_executable_ci_contract(self) -> None:
        core_commands = (
            "cargo fmt --all -- --check",
            "cargo clippy --workspace --all-targets --locked -- -D warnings",
            "cargo test --workspace --all-targets --locked",
        )
        contract_surfaces = (
            "CONTRIBUTING.md",
            "AGENTS.md",
            "docs/STANDARDS.md",
            "docs/VERIFY.md",
            ".github/workflows/ci.yml",
        )
        for relative_path in contract_surfaces:
            contents = (REPOSITORY_ROOT / relative_path).read_text(encoding="utf-8")
            for command in core_commands:
                with self.subTest(document=relative_path, command=command):
                    self.assertIn(command, contents)

        workflow = (REPOSITORY_ROOT / ".github/workflows/ci.yml").read_text(
            encoding="utf-8"
        )
        verification_guide = (REPOSITORY_ROOT / "docs/VERIFY.md").read_text(
            encoding="utf-8"
        )
        workflow_commands = (
            "cargo test --workspace --doc --locked",
            "cargo build --workspace --all-targets --locked",
            (
                "cargo deny --locked check --hide-inclusion-graph -D warnings "
                "-A license-not-encountered -A unmatched-skip "
                "-A unnecessary-skip"
            ),
            (
                "cargo deny --manifest-path fuzz/Cargo.toml --locked check "
                "--hide-inclusion-graph -D warnings"
            ),
        )
        for command in workflow_commands:
            with self.subTest(command=command):
                self.assertIn(command, workflow)
                self.assertIn(command, verification_guide)
        self.assertIn(
            "- name: Test\n        run: cargo test --workspace --all-targets --locked",
            workflow,
        )
        self.assertIn(
            "- name: Documentation tests\n"
            "        run: cargo test --workspace --doc --locked",
            workflow,
        )
        self.assertRegex(workflow, r"cargo llvm-cov --workspace\s+--locked")
        self.assertEqual(workflow.count("--exclude jxl-color"), 1)
        self.assertEqual(workflow.count("--exclude jxl-render"), 1)
        exclusion_matches = re.findall(
            r"--ignore-filename-regex '([^']+)'",
            workflow,
        )
        self.assertEqual(len(exclusion_matches), 1)
        exclusion = re.compile(exclusion_matches[0])
        rust_files = {
            path.relative_to(REPOSITORY_ROOT).as_posix()
            for root in ("crates", "fuzz", "vendor")
            for path in (REPOSITORY_ROOT / root).rglob("*.rs")
        }
        excluded = {path for path in rust_files if exclusion.search(path)}
        self.assertEqual(
            excluded,
            {
                "crates/viewr-decode/src/main.rs",
                "crates/viewr/src/app.rs",
                "crates/viewr/src/gpu.rs",
                "crates/viewr/src/main.rs",
                "crates/viewr/src/sandbox.rs",
                "crates/viewr/src/worker_limit.rs",
            },
        )

        privacy_command_parts = (
            "cargo deny --locked check --hide-inclusion-graph -D warnings",
            "-A license-not-encountered -A unmatched-skip -A unnecessary-skip",
        )
        for relative_path in (
            "scripts/privacy-check.ps1",
            "scripts/privacy-check.sh",
        ):
            contents = (REPOSITORY_ROOT / relative_path).read_text(encoding="utf-8")
            for command_part in privacy_command_parts:
                with self.subTest(document=relative_path, command=command_part):
                    self.assertIn(command_part, contents)

        deny_policy = (REPOSITORY_ROOT / "deny.toml").read_text(encoding="utf-8")
        self.assertIn('multiple-versions = "deny"', deny_policy)
        self.assertNotIn('multiple-versions = "warn"', deny_policy)

    def test_agents_md_keeps_the_shared_baseline(self) -> None:
        agents = (REPOSITORY_ROOT / "AGENTS.md").read_text(encoding="utf-8")
        start = "<!-- agent-baseline v1. Shared across repositories. Edit the canonical copy, not this block. -->"
        end = "<!-- end agent-baseline v1 -->"
        self.assertIn(start, agents)
        self.assertIn(end, agents)
        self.assertLess(agents.index("## Layout and seams"), agents.index(start))
        self.assertLess(agents.index(end), agents.index("## Verify"))
        self.assertLess(agents.index("## Verify"), agents.index("## Repository gates"))
        self.assertIn("### Start tidy, stop tidy", agents)
        self.assertIn("git fetch --prune", agents)
        self.assertIn("check PR state, not only", agents)
        self.assertIn("never with `--force`", agents)
        self.assertIn("only when the maintainer asked", agents)
        self.assertLess(len(agents.splitlines()), 200)
        self.assertLess(len(agents.encode()), 32 * 1024)

    def test_claude_md_imports_canonical_agents_md(self) -> None:
        claude = (REPOSITORY_ROOT / "CLAUDE.md").read_text(encoding="utf-8")
        self.assertIn("@AGENTS.md", claude)
        for command in (
            "cargo fmt --all -- --check",
            "cargo clippy --workspace --all-targets --locked -- -D warnings",
            "cargo test --workspace --all-targets --locked",
        ):
            with self.subTest(command=command):
                self.assertNotIn(command, claude)

    def test_linux_runtime_libraries_match_the_launch_check(self) -> None:
        """Every library the launch check probes is named in the install guide."""
        startup = (REPOSITORY_ROOT / "crates/viewr/src/startup.rs").read_text(
            encoding="utf-8"
        )
        sonames = re.findall(r'sonames: &\["([^"]+)"', startup)
        debian_packages = re.findall(r'debian: "([^"]+)"', startup)
        self.assertEqual(len(sonames), 6)
        self.assertEqual(len(debian_packages), len(sonames))

        install = (REPOSITORY_ROOT / "docs/INSTALL.md").read_text(encoding="utf-8")
        for soname in sonames:
            with self.subTest(soname=soname):
                self.assertIn(soname, install)
        for package in debian_packages:
            with self.subTest(package=package):
                self.assertIn(package, install)
        self.assertIn("`viewr doctor` checks the windowing libraries", install)

    def test_documentation_never_instructs_a_platform_security_bypass(self) -> None:
        documents = [
            *REPOSITORY_ROOT.glob("*.md"),
            *(REPOSITORY_ROOT / "docs").rglob("*.md"),
            *(REPOSITORY_ROOT / ".github").rglob("*.md"),
            *(REPOSITORY_ROOT / "packaging").rglob("*.md"),
        ]
        forbidden = (
            "spctl --master-disable",
            "xattr -dr com.apple.quarantine",
            "set-executionpolicy bypass",
            "set-executionpolicy unrestricted",
            "--no-sandbox",
        )
        for document in sorted(set(documents)):
            contents = document.read_text(encoding="utf-8").casefold()
            for instruction in forbidden:
                with self.subTest(document=document, instruction=instruction):
                    self.assertNotIn(instruction, contents)

    def test_pre_one_version_path_builds_product_before_distribution(self) -> None:
        roadmap = (REPOSITORY_ROOT / "docs/ROADMAP.md").read_text(encoding="utf-8")
        standards = (REPOSITORY_ROOT / "docs/STANDARDS.md").read_text(encoding="utf-8")
        publishing = (REPOSITORY_ROOT / "docs/PUBLISHING.md").read_text(
            encoding="utf-8"
        )
        ordered_gates = (
            "| **v0.2.0** | Reliability architecture beta |",
            "| **v0.3.0** | Display-correct SDR preview |",
            "| **v0.4.0** | File-coherence preview |",
            "| **v0.5.0** | Format-contract preview |",
            "| **v0.6.0** | Integrated product-quality beta |",
            "| **v0.7.0** | Accessibility preview |",
            "| **v0.8.0** | Release-readiness beta |",
            "| **v0.9.0** | Product-quality release candidate |",
        )
        positions = [roadmap.index(gate) for gate in ordered_gates]
        self.assertEqual(positions, sorted(positions))
        self.assertIn("Immediate focus: v0.9 desktop validation", roadmap)
        self.assertIn("### Next steps to v0.9.0", roadmap)
        self.assertIn("### Version state and update points", roadmap)
        self.assertIn("Native platform trust | Optional distribution work", roadmap)
        self.assertIn("explicitly unsigned pre-1.0 preview", standards)
        self.assertIn("Publisher signing is optional for v0.9 and 1.0", standards)
        self.assertIn(
            "Both v0.9 and 1.0 can be completed with a non-publishing candidate run.",
            roadmap,
        )
        self.assertIn("verify the published assets", standards)
        self.assertIn("Disclose unsigned binaries", standards)
        self.assertNotIn("after signing credentials", roadmap)
        self.assertNotIn(
            "Publisher authentication remains a v0.9 and 1.0 gate", standards
        )
        self.assertIn("## Version state policy", publishing)
        self.assertIn("Steps 7 through 10 apply only when publishing", publishing)
        self.assertIn("## Optional publisher signing", publishing)
        quality = (REPOSITORY_ROOT / "docs/PRODUCT-QUALITY.md").read_text(
            encoding="utf-8"
        )
        self.assertIn("## Validation by environment", quality)
        self.assertIn("PRODUCT-QUALITY.md#validation-by-environment", roadmap)
        self.assertIn("full commit SHA plus one non-publishing", publishing)
        self.assertLess(
            publishing.index("`docs/releases/v<version>.md`"),
            publishing.index("git tag -a v0.9.0"),
        )
        self.assertNotIn("git tag -a v0.8.0", publishing)
        self.assertNotIn("git tag -a v0.6.0", publishing)

    def test_docs_do_not_claim_viewr_update_is_unreleased_after_v0711(self) -> None:
        stale_phrases = (
            "source after the v0.7.11 tag",
            "not in the published v0.7.11 archives",
            "The current unsigned attested preview is\nv0.7.11",
        )
        checked = (
            "docs/ARCHITECTURE.md",
            "docs/STANDARDS.md",
            "docs/STACK.md",
            "docs/PRODUCT-QUALITY.md",
            "docs/ROADMAP.md",
            "docs/PUBLISHING.md",
            "docs/ACCESSIBILITY.md",
        )
        for relative_path in checked:
            contents = (REPOSITORY_ROOT / relative_path).read_text(encoding="utf-8")
            for phrase in stale_phrases:
                with self.subTest(document=relative_path, phrase=phrase):
                    self.assertNotIn(phrase, contents)

    def test_roadmap_uses_gates_instead_of_schedule_estimates(self) -> None:
        roadmap = (REPOSITORY_ROOT / "docs/ROADMAP.md").read_text(encoding="utf-8")
        self.assertIn("There are no calendar promises or duration estimates", roadmap)
        for estimate in (
            "will take",
            "should take",
            "estimated time",
            "target date",
            "eta:",
        ):
            with self.subTest(estimate=estimate):
                self.assertNotIn(estimate, roadmap.casefold())

    def test_first_run_and_help_copy_stay_one_catalog(self) -> None:
        shortcuts = (REPOSITORY_ROOT / "crates/viewr/src/shortcuts.rs").read_text(
            encoding="utf-8"
        )
        match = re.search(r'FIRST_RUN_SCOPE: &str = "([^"]+)";', shortcuts)
        self.assertIsNotNone(match, "missing FIRST_RUN_SCOPE string")
        scope = match.group(1)
        self.assertIn("drop a file or folder", scope)

        for relative_path in (
            "docs/PRODUCT-QUALITY.md",
            "scripts/accessibility-smoke.ps1",
        ):
            contents = (REPOSITORY_ROOT / relative_path).read_text(encoding="utf-8")
            with self.subTest(document=relative_path):
                self.assertIn(scope, contents)

        readme = (REPOSITORY_ROOT / "README.md").read_text(encoding="utf-8")
        self.assertNotIn("`A`/`D`", readme)
        self.assertIn("`[` / `]`", readme)
        self.assertIn("Space tap fits", readme)

        product_quality = (REPOSITORY_ROOT / "docs/PRODUCT-QUALITY.md").read_text(
            encoding="utf-8"
        )
        self.assertIn("It does not close v0.6", product_quality)
        self.assertIn(
            "Do not claim representative-hardware acceptance", product_quality
        )
        roadmap = (REPOSITORY_ROOT / "docs/ROADMAP.md").read_text(encoding="utf-8")
        self.assertIn("PRODUCT-QUALITY.md", roadmap)
        release_artifact = (REPOSITORY_ROOT / "scripts/release_artifact.py").read_text(
            encoding="utf-8"
        )
        self.assertIn('"docs/PRODUCT-QUALITY.md"', release_artifact)
        self.assertIn("Candidate workflow run", product_quality)
        self.assertIn("scripts/product_quality_evidence.py gate", product_quality)
        self.assertIn(
            "downloads that\nrun into a fresh temporary directory", product_quality
        )
        self.assertIn("product-quality-fixtures", product_quality)
        self.assertIn("gen_product_quality_fixtures", product_quality)

    def test_macos_baseline_stays_separate_from_evidence(self) -> None:
        """Intent, declared floors, and missing hardware receipts stay distinct."""
        install = (REPOSITORY_ROOT / "docs/INSTALL.md").read_text(encoding="utf-8")
        architecture = (REPOSITORY_ROOT / "docs/ARCHITECTURE.md").read_text(
            encoding="utf-8"
        )
        product_quality = (REPOSITORY_ROOT / "docs/PRODUCT-QUALITY.md").read_text(
            encoding="utf-8"
        )
        plist = (REPOSITORY_ROOT / "packaging/macos/Info.plist").read_text(
            encoding="utf-8"
        )
        toolchain = (REPOSITORY_ROOT / "rust-toolchain.toml").read_text(
            encoding="utf-8"
        )
        lock = (REPOSITORY_ROOT / "Cargo.lock").read_text(encoding="utf-8")
        ci = (REPOSITORY_ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        called = (REPOSITORY_ROOT / ".github/workflows/dependabot-ci.yml").read_text(
            encoding="utf-8"
        )
        release = (REPOSITORY_ROOT / ".github/workflows/release.yml").read_text(
            encoding="utf-8"
        )

        channel = re.search(r'channel = "([^"]+)"', toolchain)
        self.assertIsNotNone(channel, "missing toolchain channel")
        assert channel is not None
        self.assertIn(f"pinned Rust toolchain, {channel.group(1)},", install)

        for package, documented in (("winit", "0.30.13"), ("wgpu-hal", "30.0.2")):
            version = self.package_version(lock, package)
            self.assertEqual(version, documented)
            self.assertIn(f"{package} {version}", install)

        for target in ("aarch64-apple-darwin", "x86_64-apple-darwin"):
            deployment = self.apple_deployment_target(target)
            self.assertIn(f"`{target}` at deployment target {deployment}", install)
            self.assertIn(f"- os: macos-latest\n            target: {target}", release)

        self.assertIn(
            "<key>LSMinimumSystemVersion</key>\n  <string>12.0</string>", plist
        )
        cargo_toml = (REPOSITORY_ROOT / "Cargo.toml").read_text(encoding="utf-8")
        workspace_version = re.search(r'(?m)^version = "(\d+\.\d+\.\d+)"', cargo_toml)
        self.assertIsNotNone(workspace_version, "missing workspace version")
        assert workspace_version is not None
        version = workspace_version.group(1)
        self.assertIn(
            f"<key>CFBundleShortVersionString</key>\n  <string>{version}</string>",
            plist,
        )
        appx = (REPOSITORY_ROOT / "packaging/windows/AppxManifest.xml").read_text(
            encoding="utf-8"
        )
        self.assertIn(f'Version="{version}.0"', appx)
        self.assertIn("strictest declared floor is macOS 12.0", install)
        self.assertIn("declared floor is the 11.0 link target", install)
        self.assertIn("not a runtime qualification", install)
        self.assertIn("Any Apple Silicon generation", " ".join(install.split()))
        self.assertIn(
            "viewr-<version>-aarch64-apple-darwin.zip",
            install,
        )
        self.assertIn("viewr-<version>-x86_64-apple-darwin.zip", install)
        self.assertIn("Existing Intel releases remain", install)

        self.assertIn("fmt / clippy / test (macos-latest)", architecture)
        self.assertIn("arm64 macOS 26", architecture)
        self.assertIn(
            "does not boot the declared minimum operating system", architecture
        )
        self.assertIn("[install guide](INSTALL.md)", architecture)
        self.assertIn("os: [ubuntu-latest, windows-latest]", ci)
        self.assertIn("name: fmt / clippy / test (macos-latest)", ci)
        self.assertIn("Detect macOS-relevant changes", ci)
        self.assertIn("scripts/macos_ci_changes.py", ci)
        self.assertIn('cron: "30 10 * * *"', ci)
        self.assertIn("os: [ubuntu-latest, windows-latest]", called)
        self.assertIn("quality-macos:", called)
        self.assertIn("name: fmt / clippy / test (${{ matrix.os }})", ci)

        self.assertIn(
            "| macOS | Apple Silicon Retina laptop plus an external display, including a live move between them | Not yet recorded |",
            product_quality,
        )
        self.assertIn("Any Apple Silicon generation", product_quality)
        for row in (
            "Portable floor | Apple Silicon, macOS 11.0, arm64 archive",
            "Bundle floor | Apple Silicon, macOS 12.0, sandbox bundle",
        ):
            self.assertIn(row, product_quality)
        for document in (install, architecture, product_quality):
            self.assertNotRegex(document, r"(?i)original[- ]M1")
        self.assertNotIn("| Original chip |", product_quality)
        for claim in (
            "tested on an original M1",
            "qualified on original M1",
            "M1 acceptance passed",
        ):
            for document in (install, architecture, product_quality):
                with self.subTest(claim=claim):
                    self.assertNotIn(claim, document)

        assignment = "MACOSX_DEPLOYMENT_TARGET="
        for relative in (".github", "scripts", "packaging", "crates"):
            root = REPOSITORY_ROOT / relative
            for path in root.rglob("*"):
                if not path.is_file() or path.suffix.lower() not in {
                    ".yml",
                    ".yaml",
                    ".py",
                    ".sh",
                    ".ps1",
                    ".rs",
                    ".toml",
                    ".plist",
                }:
                    continue
                if path.name == "test_documentation.py":
                    continue
                text = path.read_text(encoding="utf-8")
                with self.subTest(path=path.relative_to(REPOSITORY_ROOT)):
                    self.assertNotIn(assignment, text)

    @staticmethod
    def package_version(lock_text: str, name: str) -> str:
        marker = f'name = "{name}"\nversion = "'
        start = lock_text.index(marker) + len(marker)
        return lock_text[start : lock_text.index('"', start)]

    @staticmethod
    def apple_deployment_target(target: str) -> str:
        completed = subprocess.run(
            ["rustc", "--print", "deployment-target", "--target", target],
            check=True,
            capture_output=True,
            text=True,
        )
        prefix = "MACOSX_DEPLOYMENT_TARGET="
        line = completed.stdout.strip()
        if not line.startswith(prefix):
            raise AssertionError(f"unexpected deployment target output: {line}")
        return line.removeprefix(prefix)


if __name__ == "__main__":
    unittest.main()
