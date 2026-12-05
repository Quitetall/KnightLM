#!/usr/bin/env python3
"""Turn a trained adapter into the app's next checkpoint: a tarball, a manifest edit, a release.

    python3 scripts/publish_checkpoint.py --adapter-dir DIR --tag model-run2-t4-v1 [--upload]

What it does, in order:
1. checks DIR holds a PEFT adapter (adapter_config.json, adapter_model.safetensors; no file over 64 MB);
2. writes `<out>/<archive>.tar.gz` (`<dir>/<file>` entries, sorted, fixed times, no links) so the
   same adapter always gives the same bytes and the same hash;
3. rewrites the `"adapter"` block of apps/rusty-brick-chess/src/knightlm_manifest.json (url, sha256,
   size, dir, per-file sizes and hashes). Nothing else in the manifest changes;
4. prints the `gh release create` command, and runs it only with `--upload`.

The app downloads whatever the manifest names, so after this a checkpoint swap is one reviewed
manifest change: no Rust, no UI. The URL must be a `model-*` release of this repository
(model_runtime.rs refuses anything else).
"""

import argparse
import gzip
import hashlib
import io
import json
import re
import subprocess
import sys
import tarfile
from pathlib import Path

REPO = "Quitetall/KnightLM"
MANIFEST = Path(__file__).resolve().parents[1] / "apps/rusty-brick-chess/src/knightlm_manifest.json"
REQUIRED = ("adapter_config.json", "adapter_model.safetensors")
MAX_FILE = 64 * 1024 * 1024
NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*$")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def adapter_files(directory: Path):
    """The plain files of the adapter, sorted. Refuses links, subdirectories and oversized files."""
    files = []
    for path in sorted(directory.iterdir()):
        if path.is_symlink() or not path.is_file():
            raise SystemExit(f"{path} is not a plain file; an adapter directory holds plain files only")
        if path.stat().st_size > MAX_FILE:
            raise SystemExit(f"{path.name} is over 64 MB; the app refuses it")
        if not NAME.match(path.name):
            raise SystemExit(f"unsafe file name {path.name!r}")
        files.append(path)
    missing = [name for name in REQUIRED if name not in {p.name for p in files}]
    if missing:
        raise SystemExit(f"{directory} is not an adapter: missing {', '.join(missing)}")
    return files


def build_tarball(directory: Path, dir_name: str, files) -> bytes:
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.PAX_FORMAT) as tar:
        top = tarfile.TarInfo(dir_name)
        top.type, top.mode = tarfile.DIRTYPE, 0o755
        tar.addfile(top)
        for path in files:
            data = path.read_bytes()
            info = tarfile.TarInfo(f"{dir_name}/{path.name}")
            info.size, info.mode = len(data), 0o644
            tar.addfile(info, io.BytesIO(data))
    out = io.BytesIO()
    with gzip.GzipFile(fileobj=out, mode="wb", mtime=0) as gz:  # mtime 0: the bytes depend on the adapter only
        gz.write(raw.getvalue())
    return out.getvalue()


def adapter_block(tag: str, archive: str, dir_name: str, tarball: bytes, files) -> str:
    entries = ",\n".join(
        f'      {{"name": "{p.name}", "size": {p.stat().st_size}, "sha256": "{sha256(p.read_bytes())}"}}' for p in files
    )
    return (
        '  "adapter": {\n'
        f'    "url": "https://github.com/{REPO}/releases/download/{tag}/{archive}",\n'
        f'    "sha256": "{sha256(tarball)}",\n'
        f'    "size": {len(tarball)},\n'
        f'    "dir": "{dir_name}",\n'
        '    "files": [\n'
        f"{entries}\n"
        "    ]\n"
        "  },\n"
    )


def patch_manifest(text: str, block: str) -> str:
    pattern = re.compile(r'  "adapter": \{.*?\n  \},\n', re.S)
    if len(pattern.findall(text)) != 1:
        raise SystemExit("the manifest has no single adapter block to replace")
    patched = pattern.sub(lambda _m: block, text, count=1)
    json.loads(patched)  # still valid JSON
    return patched


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--adapter-dir", type=Path, required=True)
    ap.add_argument("--tag", required=True, help="release tag, must start with model-")
    ap.add_argument("--name", help="adapter directory name inside the archive (default: knightlm-<tag minus model->)")
    ap.add_argument("--out", type=Path, default=Path("."), help="where the tarball is written")
    ap.add_argument("--manifest", type=Path, default=MANIFEST)
    ap.add_argument("--upload", action="store_true", help="run gh release create (publishes a public release)")
    args = ap.parse_args(argv)

    if not args.tag.startswith("model-") or not NAME.match(args.tag) or ".." in args.tag:
        raise SystemExit("--tag must look like model-run2-t4-v1")
    dir_name = args.name or "knightlm-" + args.tag[len("model-") :]
    if not NAME.match(dir_name):
        raise SystemExit(f"unsafe --name {dir_name!r}")
    archive = f"{dir_name}.tar.gz"
    files = adapter_files(args.adapter_dir)
    tarball = build_tarball(args.adapter_dir, dir_name, files)
    args.out.mkdir(parents=True, exist_ok=True)
    out = args.out / archive
    out.write_bytes(tarball)
    block = adapter_block(args.tag, archive, dir_name, tarball, files)
    args.manifest.write_text(patch_manifest(args.manifest.read_text(), block))
    print(f"wrote {out} ({len(tarball)} bytes, sha256 {sha256(tarball)})")
    print(f"updated {args.manifest}")
    cmd = [
        "gh",
        "release",
        "create",
        args.tag,
        str(out),
        "-R",
        REPO,
        "--title",
        args.tag,
        "--notes",
        f"KnightLM adapter checkpoint {args.tag}. sha256 {sha256(tarball)}.",
    ]
    print("release command:\n  " + " ".join(cmd))
    if args.upload:
        subprocess.run(cmd, check=True)
    else:
        print("not uploaded (pass --upload). The manifest must not merge before the release exists.")


if __name__ == "__main__":
    sys.exit(main())
