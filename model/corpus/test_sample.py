"""The bundled Lichess sample builds a real, audited corpus: the path `just sample-corpus` takes."""

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SAMPLE = ROOT / "fixtures/lichess-sample/lichess_2026-09_sample.pgn.zst"
BINARY = next((p for p in (ROOT / "target/debug/knightlm", ROOT / "target/release/knightlm") if p.exists()), None)
SIZES = ["--train-games", "200", "--holdout-games", "20", "--candidates", "600"]


def pipeline(*args):
    return subprocess.run(
        [sys.executable, "-m", "model.corpus.pipeline", *map(str, args)],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=300,
    )


@unittest.skipUnless(BINARY, "knightlm binary not built (cargo build -p knightlm-cli)")
@unittest.skipUnless(shutil.which("zstd"), "zstd not installed")
class SampleCorpusTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="knightlm-sample-"))
        self.addCleanup(shutil.rmtree, self.tmp)

    def build(self, name):
        out = self.tmp / name
        done = pipeline("build", "--pgn", SAMPLE, "--output", out, "--knightlm", BINARY, "--reasoning", *SIZES)
        self.assertEqual(done.returncode, 0, done.stderr)
        return out

    def test_sample_builds_audits_and_rebuilds_identically(self):
        first = self.build("a")
        audit = pipeline("audit", first, "--knightlm", BINARY)
        self.assertEqual(audit.returncode, 0, audit.stderr)
        self.assertIn("Accepted 200 train and 20 holdout games", audit.stdout)
        second = self.build("b")
        manifest = lambda root: json.loads((root / "manifest.json").read_text())["shards"]  # noqa: E731
        self.assertEqual(manifest(first), manifest(second))

    def test_sample_refuses_a_request_larger_than_it_holds(self):
        done = pipeline(
            "build",
            "--pgn",
            SAMPLE,
            "--output",
            self.tmp / "big",
            "--knightlm",
            BINARY,
            "--train-games",
            "200",
            "--holdout-games",
            "20",
            "--candidates",
            "5000",
        )
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("eligible decisions", done.stderr)


if __name__ == "__main__":
    unittest.main()
