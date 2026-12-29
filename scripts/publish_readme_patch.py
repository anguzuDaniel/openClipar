#!/usr/bin/env python3
"""Publish (or dry-run) a README-only patch of the root `openclipar` npm package.

The npm README shown on npmjs.com is baked into each published version's tarball
and cannot be edited without publishing a new version. A full release rebuilds all
six platform payload packages, which requires the cross-platform release CI. When
only the README / launcher wrapper changed, this script republishes just the root
`openclipar` package at a new version while pinning `optionalDependencies` to an
already-published set of platform binaries, so no native rebuild is needed.

Usage:
    # Dry-run (default): stage + `npm pack --dry-run`, publish nothing.
    python3 scripts/publish_readme_patch.py 0.1.3 0.1.0

    # Actually publish (requires `npm login`):
    python3 scripts/publish_readme_patch.py 0.1.3 0.1.0 --publish

version           Root package version to publish (must not already exist on npm).
binaries_version  Version whose `<v>-<triple>` platform payloads already exist on
                  npm and will be reused (e.g. the last full release).
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
CODEX_CLI_ROOT = REPO_ROOT / "codex-cli"
PACKAGE_JSON = CODEX_CLI_ROOT / "package.json"
README = REPO_ROOT / "README.md"

# alias name -> npm dist-tag suffix for each platform payload.
PLATFORM_PACKAGES = {
    "openclipar-linux-x64": "linux-x64",
    "openclipar-linux-arm64": "linux-arm64",
    "openclipar-darwin-x64": "darwin-x64",
    "openclipar-darwin-arm64": "darwin-arm64",
    "openclipar-win32-x64": "win32-x64",
    "openclipar-win32-arm64": "win32-arm64",
}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", help="Root package version to publish.")
    parser.add_argument(
        "binaries_version",
        help="Existing platform-payload version to reuse (e.g. 0.1.0).",
    )
    parser.add_argument(
        "--publish",
        action="store_true",
        help="Run `npm publish`. Without this flag the script only does a dry-run pack.",
    )
    parser.add_argument(
        "--otp",
        help="One-time password for npm 2FA (required when the account enforces 2FA on publish).",
    )
    args = parser.parse_args()

    base = json.loads(PACKAGE_JSON.read_text(encoding="utf-8"))
    if not README.exists():
        print(f"error: {README} not found", file=sys.stderr)
        return 1

    package_json = {
        "name": base["name"],
        "version": args.version,
        "description": base["description"],
        "license": base.get("license", "Apache-2.0"),
        "bin": base["bin"],
        "type": base.get("type", "module"),
        "engines": base.get("engines", {"node": ">=16"}),
        "files": ["bin/codex.js", "bin/update.js", "README.md", "LICENSE", "NOTICE"],
        "repository": base.get("repository"),
        "optionalDependencies": {
            alias: f"npm:{base['name']}@{args.binaries_version}-{suffix}"
            for alias, suffix in PLATFORM_PACKAGES.items()
        },
    }

    with tempfile.TemporaryDirectory(prefix="openclipar-readme-patch-") as tmp:
        staging = Path(tmp)
        (staging / "bin").mkdir(parents=True)
        for filename in ("codex.js", "update.js"):
            shutil.copy2(CODEX_CLI_ROOT / "bin" / filename, staging / "bin" / filename)
        shutil.copy2(README, staging / "README.md")
        shutil.copy2(CODEX_CLI_ROOT / "LICENSE", staging / "LICENSE")
        shutil.copy2(CODEX_CLI_ROOT / "NOTICE", staging / "NOTICE")
        (staging / "package.json").write_text(
            json.dumps(package_json, indent=2) + "\n", encoding="utf-8"
        )

        if args.publish:
            cmd = ["npm", "publish", "--access", "public"]
            if args.otp:
                cmd += ["--otp", args.otp]
        else:
            cmd = ["npm", "pack", "--dry-run"]
        print(
            f"Staged openclipar@{args.version} (binaries {args.binaries_version}) in {staging}"
        )
        printable = [("--otp" if c == args.otp and args.otp else c) for c in cmd]
        print(f"Running: {' '.join(printable)} (cwd={staging})")
        result = subprocess.run(cmd, cwd=staging)
        return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
