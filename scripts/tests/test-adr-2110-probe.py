#!/usr/bin/env python3
"""The elevation probe of scripts/activation/adr-2110-check.py reads the boot line
the server writes (VC-ADR-2110-PROBE-OLD-WORDING).

The line is taken from the Rust source, so rewording it there fails here.
"""

import importlib.util
import pathlib
import re
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]


def load_probe():
    spec = importlib.util.spec_from_file_location(
        "adr_2110_check", ROOT / "scripts/activation/adr-2110-check.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def server_boot_line():
    """The elevation actor's boot line, with every placeholder filled by a number."""
    source = (ROOT / "src/actors/elevation_actor.rs").read_text()
    found = re.search(r'"(\[Elevation\] boot reconciliation: (?:[^"\\]|\\.|\\\n)*)"', source)
    assert found, "the server no longer writes an elevation boot line"
    line = re.sub(r"\\\n\s*", "", found.group(1))
    numbers = iter(range(3, 100))
    return re.sub(r"\{[^}]*\}", lambda _: str(next(numbers)), line)


class ElevationProbe(unittest.TestCase):
    def probe(self, lines):
        module = load_probe()
        with tempfile.NamedTemporaryFile("w", suffix=".log") as log:
            log.write("\n".join(lines) + "\n")
            log.flush()
            module.LOG_PATH = log.name
            return module.probe_elevation()

    def test_a_healthy_boot_passes(self):
        got = self.probe(
            [
                "Starting Rust backend from x...",
                "[AppState] ElevationActor started (ACSP knowledge-elevation panel live)",
                server_boot_line(),
            ]
        )
        self.assertEqual(got["verdict"], "PASS", got)
        self.assertEqual((got["evidence"].get("pending"), got["evidence"].get("timed_out")), (3, 4))

    def test_no_boot_line_fails(self):
        got = self.probe(["[AppState] ElevationActor started (x)"])
        self.assertEqual(got["verdict"], "FAIL", got)


if __name__ == "__main__":
    unittest.main()
