"""Structured, flushed status messages for the Atlas import UI and log."""

import json


def status(message, fraction=None):
    record = {"event": "import-status", "message": message}
    if fraction is not None:
        record.update(progress=fraction, script_fraction=fraction)
    print(json.dumps(record), flush=True)
