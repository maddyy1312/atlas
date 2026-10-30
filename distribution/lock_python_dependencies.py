#!/usr/bin/env python3
"""Explicit maintainer-only refresh of version-pinned wheel SHA-256 allowlists.

Review catalog versions first, then run this script and review the lock diff.
Installation consumes the checked-in lock, never live PyPI metadata.
"""

import json, re, urllib.request
from pathlib import Path

BASE = Path(__file__).resolve().parent


def main():
    packages = json.loads((BASE / "tool-catalog.json").read_text(encoding="utf-8"))[
        "python_packages"
    ]
    lines = [
        "# Generated from the version-specific PyPI JSON API; wheels only.",
        "# Update with distribution/lock_python_dependencies.py.",
    ]
    for name, version in packages.items():
        with urllib.request.urlopen(
            f"https://pypi.org/pypi/{name}/{version}/json", timeout=60
        ) as response:
            data = json.load(response)
        if data["info"]["version"] != version:
            raise ValueError("Unexpected package version")
        hashes = sorted(
            {
                item["digests"]["sha256"]
                for item in data["urls"]
                if item["packagetype"] == "bdist_wheel" and not item.get("yanked")
            }
        )
        if not hashes or any(
            not re.fullmatch("[0-9a-f]{64}", digest) for digest in hashes
        ):
            raise ValueError("Invalid or missing wheel hashes for " + name)
        continuation = " " + chr(92) + chr(10)
        lines.append(
            f"{name}=={version}"
            + continuation
            + continuation.join("    --hash=sha256:" + digest for digest in hashes)
        )
    (BASE / "python-requirements.lock").write_text(
        "\n".join(lines) + "\n", encoding="utf-8"
    )


if __name__ == "__main__":
    main()
