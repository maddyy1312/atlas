"""Explicit paths for optional, locally generated integration-test fixtures."""

import os
from pathlib import Path
import unittest

BASE = Path(__file__).resolve().parents[1]


def fixture_file(kind, name):
    variable = "ATLAS_TEST_DATA" if kind == "data" else "ATLAS_TEST_EVIDENCE"
    path = Path(os.environ.get(variable, BASE / kind)) / name
    if not path.is_file():
        raise unittest.SkipTest(
            f"Local {kind} fixture missing: {name}; set {variable} to its directory"
        )
    return path


def data_file(name):
    return fixture_file("data", name)


def evidence_file(name):
    return fixture_file("evidence", name)
