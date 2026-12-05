#!/usr/bin/env python3
"""publish_checkpoint.py: the tarball is what the app's extractor accepts, the manifest edit is exact,
and a bad adapter or tag is refused."""

import hashlib
import io
import json
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import publish_checkpoint as pc  # noqa: E402


def adapter(root: Path, **extra):
    d = root / "adapter"
    d.mkdir()
    (d / "adapter_config.json").write_text('{"r": 8}')
    (d / "adapter_model.safetensors").write_bytes(b"weights" * 10)
    for name, data in extra.items():
        (d / name).write_bytes(data)
    return d


class Publish(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.manifest = self.root / "m.json"
        self.manifest.write_text(pc.MANIFEST.read_text())

    def tearDown(self):
        self.tmp.cleanup()

    def run_pc(self, d, tag="model-run2-t4-v1", **kw):
        args = [
            "--adapter-dir",
            str(d),
            "--tag",
            tag,
            "--out",
            str(self.root / "out"),
            "--manifest",
            str(self.manifest),
        ]
        pc.main(args)

    def test_manifest_edit_is_exact_and_deterministic(self):
        before = json.loads(self.manifest.read_text())
        d = adapter(self.root, **{"MODEL_CARD.md": b"card"})
        self.run_pc(d)
        after = json.loads(self.manifest.read_text())
        self.assertEqual(after["base"], before["base"])
        self.assertEqual(after["python"], before["python"])
        a = after["adapter"]
        self.assertEqual(
            a["url"],
            "https://github.com/Quitetall/KnightLM/releases/download/model-run2-t4-v1/knightlm-run2-t4-v1.tar.gz",
        )
        tarball = (self.root / "out" / "knightlm-run2-t4-v1.tar.gz").read_bytes()
        self.assertEqual(a["sha256"], hashlib.sha256(tarball).hexdigest())
        self.assertEqual(a["size"], len(tarball))
        self.assertEqual(
            {f["name"] for f in a["files"]}, {"adapter_config.json", "adapter_model.safetensors", "MODEL_CARD.md"}
        )
        for f in a["files"]:
            data = (d / f["name"]).read_bytes()
            self.assertEqual((f["size"], f["sha256"]), (len(data), hashlib.sha256(data).hexdigest()))
        # the same adapter always packs to the same bytes
        self.run_pc(d)
        self.assertEqual(tarball, (self.root / "out" / "knightlm-run2-t4-v1.tar.gz").read_bytes())

    def test_tarball_has_only_plain_entries_under_the_dir(self):
        d = adapter(self.root)
        self.run_pc(d)
        with tarfile.open(self.root / "out" / "knightlm-run2-t4-v1.tar.gz") as tar:
            kinds = {m.name: m.type for m in tar.getmembers()}
        self.assertEqual(
            kinds,
            {
                "knightlm-run2-t4-v1": tarfile.DIRTYPE,
                "knightlm-run2-t4-v1/adapter_config.json": tarfile.REGTYPE,
                "knightlm-run2-t4-v1/adapter_model.safetensors": tarfile.REGTYPE,
            },
        )

    def test_refusals(self):
        d = adapter(self.root)
        for tag in ("v0.2.0", "model-../x", "model-a/b"):
            with self.assertRaises(SystemExit, msg=tag):
                self.run_pc(d, tag=tag)
        (d / "adapter_config.json").unlink()
        with self.assertRaises(SystemExit):  # not an adapter
            self.run_pc(d)
        d2 = self.root / "d2"
        d2.mkdir()
        (d2 / "adapter_config.json").write_text("{}")
        (d2 / "adapter_model.safetensors").write_bytes(b"x")
        (d2 / "link").symlink_to(d2 / "adapter_config.json")
        with self.assertRaises(SystemExit):  # links are refused
            self.run_pc(d2)
        self.assertEqual(
            json.loads(self.manifest.read_text()), json.loads(pc.MANIFEST.read_text())
        )  # nothing was written

    def test_the_embedded_manifest_block_is_replaceable(self):
        text = pc.MANIFEST.read_text()
        self.assertEqual(len(pc.re.compile(r'  "adapter": \{.*?\n  \},\n', pc.re.S).findall(text)), 1)


if __name__ == "__main__":
    unittest.main()
