#!/usr/bin/env python3
"""Choose the one Dependabot pull request a records run may update.

The records workflow learns the candidate commit from the workflow_run
payload, then asks GitHub which open pull request contains that commit.
This command accepts the run only when that pull request was opened by
Dependabot on a same-repository cargo branch targeting the default branch.
Anything else is an error, including zero matches and more than one match.
"""

from __future__ import annotations

from pathlib import Path
import argparse
import json
import re
import sys

DEPENDABOT_ACTOR = "dependabot[bot]"
_SHA = re.compile(r"[0-9a-f]{40}\Z")
_REPOSITORY = re.compile(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+\Z")
_CARGO_BRANCH = re.compile(r"dependabot/cargo/(?:[A-Za-z0-9._-]+/)*[A-Za-z0-9._-]+\Z")
_DEFAULT_BRANCH = re.compile(r"[A-Za-z0-9._/-]+\Z")


def require_sha(value: str) -> str:
    """Reject anything other than a full commit SHA."""

    if _SHA.fullmatch(value) is None:
        raise SystemExit("SHA must be 40 lowercase hex characters")
    return value


def require_repository(value: str) -> str:
    """Keep API requests on an owner/name repository path."""

    if _REPOSITORY.fullmatch(value) is None:
        raise SystemExit("repository must be owner/name")
    return value


def require_cargo_branch(value: str) -> str:
    """Accept only a Dependabot cargo branch name with no parent segments."""

    if ".." in value or _CARGO_BRANCH.fullmatch(value) is None:
        raise SystemExit("head branch is not a Dependabot cargo branch")
    return value


def require_default_branch(value: str) -> str:
    """Accept a single repository branch name."""

    if (
        ".." in value
        or value.startswith("/")
        or _DEFAULT_BRANCH.fullmatch(value) is None
    ):
        raise SystemExit("default branch is not a repository branch name")
    return value


def _text(value: object, label: str) -> str:
    if not isinstance(value, str) or value == "":
        raise SystemExit(f"{label} is missing")
    return value


def _mapping(value: object, label: str) -> dict[str, object]:
    if not isinstance(value, dict):
        raise SystemExit(f"{label} is not an object")
    return value


def _pull_number(value: object) -> str:
    if isinstance(value, bool) or not isinstance(value, int) or value < 1:
        raise SystemExit("pull request number is not a positive integer")
    return str(value)


def _candidate(
    pull: dict[str, object],
    *,
    repository: str,
    head_sha: str,
    head_branch: str,
) -> dict[str, str] | None:
    """Return one open Dependabot pull request, or None when it is unrelated."""

    state = _text(pull.get("state"), "pull request state")
    user = _mapping(pull.get("user"), "pull request user")
    author = _text(user.get("login"), "pull request author")
    if state != "open" or author != DEPENDABOT_ACTOR:
        return None
    head = _mapping(pull.get("head"), "pull request head")
    base = _mapping(pull.get("base"), "pull request base")
    head_repo = _mapping(head.get("repo"), "pull request head repository")
    base_repo = _mapping(base.get("repo"), "pull request base repository")
    if _text(head_repo.get("full_name"), "pull request head repository") != repository:
        return None
    if _text(base_repo.get("full_name"), "pull request base repository") != repository:
        return None
    if _text(head.get("sha"), "pull request head SHA") != head_sha:
        return None
    if _text(head.get("ref"), "pull request head branch") != head_branch:
        return None
    return {
        "number": _pull_number(pull.get("number")),
        "base_sha": _text(base.get("sha"), "pull request base SHA"),
        "base_ref": _text(base.get("ref"), "pull request base branch"),
        "head_ref": _text(head.get("ref"), "pull request head branch"),
    }


def select_pull(
    *,
    repository: str,
    head_sha: str,
    head_branch: str,
    actor: str,
    event: str,
    head_repository: str,
    default_branch: str,
    pulls: list[object],
) -> dict[str, str]:
    """Fail closed unless exactly one open Dependabot pull request matches."""

    repository = require_repository(repository)
    head_sha = require_sha(head_sha)
    head_branch = require_cargo_branch(head_branch)
    default_branch = require_default_branch(default_branch)
    if event != "pull_request":
        raise SystemExit("records refresh only follows a pull_request workflow")
    if actor != DEPENDABOT_ACTOR:
        raise SystemExit("records refresh only follows Dependabot")
    if head_repository != repository:
        raise SystemExit("head repository must be this repository")
    matches: list[dict[str, str]] = []
    for pull in pulls:
        candidate = _candidate(
            _mapping(pull, "pull request"),
            repository=repository,
            head_sha=head_sha,
            head_branch=head_branch,
        )
        if candidate is not None:
            matches.append(candidate)
    if len(matches) != 1:
        raise SystemExit(
            f"expected one open Dependabot pull request, found {len(matches)}"
        )
    selected = matches[0]
    if selected["base_ref"] != default_branch:
        raise SystemExit("pull request does not target the default branch")
    require_sha(selected["base_sha"])
    require_cargo_branch(selected["head_ref"])
    return {
        "base_sha": selected["base_sha"],
        "head_sha": head_sha,
        "head_ref": selected["head_ref"],
        "number": selected["number"],
    }


def load_pulls(path: Path) -> list[object]:
    """Read the commit pull-request list written by the workflow."""

    payload = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(payload, list):
        raise SystemExit("pull request list must be a JSON list")
    return payload


def write_github_output(path: Path, selected: dict[str, str]) -> None:
    """Append the selected values for later workflow steps."""

    lines = (
        f"base_sha={selected['base_sha']}",
        f"head_sha={selected['head_sha']}",
        f"head_ref={selected['head_ref']}",
        f"pull_number={selected['number']}",
    )
    with path.open("a", encoding="utf-8") as handle:
        handle.write("\n".join(lines))
        handle.write("\n")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--repository", required=True)
    parser.add_argument("--head-sha", required=True)
    parser.add_argument("--head-branch", required=True)
    parser.add_argument("--actor", required=True)
    parser.add_argument("--event", required=True)
    parser.add_argument("--head-repository", required=True)
    parser.add_argument("--default-branch", required=True)
    parser.add_argument("--pulls-file", type=Path, required=True)
    parser.add_argument("--github-output", type=Path)
    args = parser.parse_args(argv)
    selected = select_pull(
        repository=args.repository,
        head_sha=args.head_sha,
        head_branch=args.head_branch,
        actor=args.actor,
        event=args.event,
        head_repository=args.head_repository,
        default_branch=args.default_branch,
        pulls=load_pulls(args.pulls_file),
    )
    if args.github_output is not None:
        write_github_output(args.github_output, selected)
    json.dump(selected, sys.stdout, indent=2)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
