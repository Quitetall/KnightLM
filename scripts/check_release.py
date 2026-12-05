#!/usr/bin/env python3
"""Check a tagged RustyBrickChess release the way docs/app/releasing.md says to, in one command.

    python3 scripts/check_release.py v0.1.0-prealpha.5            # metadata, jobs, assets
    python3 scripts/check_release.py v0.1.0-prealpha.5 --deep     # also download and run them

Each line is PASS, FAIL, WARN (known gap or a human's call) or UNKNOWN (could not be
checked). Exit status is 1 when any line FAILs. It reads GitHub through `gh` and changes
nothing: publishing the draft and editing notes stay with a person.

--deep downloads the .deb and the web tarball into a scratch directory (removed after,
unless --keep): the .deb's bundled Stockfish must answer `uci`, and the packaged web
server must start from its own directory and serve the page and /api/health.
"""

import argparse
import fnmatch
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
from pathlib import Path

REPO = "Quitetall/KnightLM"
WORKFLOW = "release.yml"
# (label, glob) for every asset a release must carry; see docs/app/releasing.md step 4.
EXPECTED_ASSETS = [
    ("Linux AppImage", "RustyBrickChess_*_amd64.AppImage"),
    ("Linux .deb", "RustyBrickChess_*_amd64.deb"),
    ("Linux .rpm", "RustyBrickChess-*.x86_64.rpm"),
    ("Windows installer", "RustyBrickChess_*_x64-setup.exe"),
    ("Windows .msi", "RustyBrickChess_*_x64_en-US.msi"),
    ("Linux web server", "rusty-brick-chess-web-linux-x64.tar.gz"),
]
WEB_ASSET = "rusty-brick-chess-web-linux-x64.tar.gz"
# The first words of the body release.yml writes; still there means nobody edited the notes.
GENERIC_BODY = "RustyBrickChess desktop pre-alpha for Linux and Windows"


def gh_json(*args):
    out = subprocess.run(["gh", *args], capture_output=True, text=True, timeout=120)
    if out.returncode != 0:
        raise RuntimeError(out.stderr.strip() or f"gh {' '.join(args)} failed")
    return json.loads(out.stdout)


# --- pure checks (unit-tested in test_check_release.py) -------------------------------


def base_version(tag):
    """v0.1.0-prealpha.5 -> 0.1.0 (the version the bundles carry in their names)."""
    m = re.fullmatch(r"v(\d+\.\d+\.\d+)(?:-.+)?", tag)
    return m.group(1) if m else None


def check_prerelease(tag, is_prerelease):
    want = "-" in tag
    if is_prerelease == want:
        return "PASS", f"pre-release flag is {is_prerelease} for a tag {'with' if want else 'without'} '-'"
    return "FAIL", f"pre-release flag is {is_prerelease}, but the tag {'has' if want else 'has no'} '-'"


def check_assets(tag, names):
    """One row per expected asset, plus a row for the version embedded in the names."""
    rows = []
    version = base_version(tag)
    for label, pattern in EXPECTED_ASSETS:
        hits = [n for n in names if fnmatch.fnmatch(n, pattern)]
        if len(hits) == 1:
            rows.append(("PASS", f"{label}: {hits[0]}"))
        elif not hits:
            rows.append(("FAIL", f"{label}: missing (expected {pattern})"))
        else:
            rows.append(("FAIL", f"{label}: {len(hits)} matches ({', '.join(hits)})"))
    versions = sorted({m.group(1) for n in names for m in [re.search(r"RustyBrickChess[_-](\d+\.\d+\.\d+)", n)] if m})
    if not versions:
        rows.append(("UNKNOWN", "bundle version: no versioned bundle to read it from"))
    elif versions == [version]:
        rows.append(("PASS", f"bundles are version {version}, as the tag says"))
    else:
        rows.append(
            (
                "WARN",
                f"bundles say {', '.join(versions)} but the tag says {version}: "
                "bump the version in src-tauri/tauri.conf.json if that is wrong",
            )
        )
    return rows


def check_jobs(jobs):
    """jobs: [{name, conclusion}]. macOS is known to get no runner (cancelled)."""
    if not jobs:
        return [("UNKNOWN", "no jobs found in the release run")]
    rows = []
    for j in jobs:
        name, concl = j["name"], j.get("conclusion") or "in progress"
        if concl == "success":
            rows.append(("PASS", f"job {name}: success"))
        elif "macos" in name.lower() and concl in ("cancelled", "skipped"):
            rows.append(("WARN", f"job {name}: {concl} (known: no macOS runner; notes must say so)"))
        elif concl == "in progress":
            rows.append(("UNKNOWN", f"job {name}: still running"))
        else:
            rows.append(("FAIL", f"job {name}: {concl}"))
    return rows


def check_notes(body):
    body = (body or "").strip()
    if not body:
        return "FAIL", "release notes are empty"
    if body.startswith(GENERIC_BODY):
        return "WARN", "release notes are still the generic draft text (docs/app/releasing.md step 5)"
    return "PASS", "release notes were edited"


# --- deep checks -------------------------------------------------------------------------


def download(tag, pattern, into):
    subprocess.run(
        ["gh", "release", "download", tag, "-R", REPO, "-p", pattern, "-D", str(into), "--clobber"],
        check=True,
        capture_output=True,
        timeout=1800,
    )
    hits = sorted(into.glob(pattern))
    if not hits:
        raise RuntimeError(f"downloaded nothing for {pattern}")
    return hits[0]


def deep_deb(tag, scratch):
    deb = download(tag, "RustyBrickChess_*_amd64.deb", scratch)
    root = scratch / "deb"
    root.mkdir()
    members = subprocess.run(["ar", "t", str(deb)], capture_output=True, text=True, check=True).stdout.split()
    data = next((m for m in members if m.startswith("data.tar")), None)
    if not data:
        return "FAIL", f".deb has no data.tar member ({members})"
    subprocess.run(["ar", "x", str(deb), data], cwd=root, check=True)
    subprocess.run(["tar", "-xf", data], cwd=root, check=True)
    engines = [p for p in root.rglob("stockfish*") if p.is_file() and os.access(p, os.X_OK)]
    if not engines:
        return "FAIL", ".deb carries no executable Stockfish"
    reply = subprocess.run([str(engines[0])], input="uci\nquit\n", capture_output=True, text=True, timeout=60)
    if "uciok" in reply.stdout:
        return "PASS", f".deb Stockfish answers uci ({engines[0].relative_to(root)})"
    return "FAIL", f".deb Stockfish did not answer uci: {reply.stdout[-200:]!r}"


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def deep_web(tag, scratch):
    tgz = download(tag, WEB_ASSET, scratch)
    root = scratch / "web"
    root.mkdir()
    with tarfile.open(tgz) as t:
        t.extractall(root, filter="data")
    home = root / "rusty-brick-chess-web-linux-x64"
    exe, index = home / "rusty-brick-chess", home / "frontend/public/index.html"
    missing = [str(p.relative_to(root)) for p in (exe, index) if not p.exists()]
    wasm = list((home / "frontend/public/pkg").glob("*.wasm"))
    if missing or not wasm:
        return "FAIL", f"web tarball is missing {missing or ['frontend/public/pkg/*.wasm']}"
    port = free_port()
    env = dict(
        os.environ, RBC_ADDR=f"127.0.0.1:{port}", RBC_DB=str(scratch / "web.db"), RBC_DATA=str(scratch / "web-data")
    )
    env.pop("RBC_STATIC", None)
    proc = subprocess.Popen([str(exe)], cwd=home, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        page = health = None
        for _ in range(60):
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=2) as r:
                    page = r.read().decode(errors="replace")
                with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/health", timeout=2) as r:
                    health = r.status
                break
            except OSError:
                time.sleep(1)
        if page and "<html" in page.lower() and health == 200:
            return "PASS", "web server starts from its own directory and serves the page and /api/health"
        return "FAIL", f"web server: page={'yes' if page else 'no'}, /api/health={health}"
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()


# --- main ---------------------------------------------------------------------------------


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("tag")
    ap.add_argument("--deep", action="store_true", help="download the .deb and web tarball and run them")
    ap.add_argument("--keep", action="store_true", help="keep the --deep scratch directory")
    a = ap.parse_args(argv)
    rows = []

    try:
        rel = gh_json(
            "release", "view", a.tag, "-R", REPO, "--json", "tagName,isDraft,isPrerelease,body,assets,targetCommitish"
        )
    except RuntimeError as e:
        print(f"FAIL     no release for {a.tag}: {e}")
        return 1
    rows.append(
        (
            "WARN" if rel["isDraft"] else "PASS",
            "release is a draft (a person publishes it)" if rel["isDraft"] else "release is published",
        )
    )
    rows.append(check_prerelease(a.tag, rel["isPrerelease"]))

    try:
        cmp = gh_json("api", f"repos/{REPO}/compare/main...{a.tag}")
        on_main = cmp["status"] in ("identical", "behind")
        rows.append(
            (
                "PASS" if on_main else "FAIL",
                f"tag is on main ({cmp['status']})"
                if on_main
                else f"tag is not on main ({cmp['status']}, {cmp['ahead_by']} commit(s) ahead)",
            )
        )
    except (RuntimeError, KeyError) as e:
        rows.append(("UNKNOWN", f"could not compare the tag with main: {e}"))

    try:
        runs = gh_json(
            "run",
            "list",
            "-R",
            REPO,
            "--workflow",
            WORKFLOW,
            "--branch",
            a.tag,
            "--json",
            "databaseId,status,conclusion",
            "-L",
            "5",
        )
        if runs:
            jobs = gh_json("run", "view", str(runs[0]["databaseId"]), "-R", REPO, "--json", "jobs")["jobs"]
            rows += check_jobs(jobs)
        else:
            rows.append(("UNKNOWN", f"no {WORKFLOW} run for {a.tag}"))
    except RuntimeError as e:
        rows.append(("UNKNOWN", f"could not read the release run: {e}"))

    names = [x["name"] for x in rel["assets"]]
    rows += check_assets(a.tag, names)
    rows.append(check_notes(rel["body"]))

    if a.deep:
        scratch = Path(
            tempfile.mkdtemp(
                prefix=f"knightlm-release-{a.tag}-", dir=os.environ.get("RELEASE_CHECK_TMP", "/mnt/4tb/tmp")
            )
        )
        try:
            for label, fn, needs in (("deb", deep_deb, "RustyBrickChess_*_amd64.deb"), ("web", deep_web, WEB_ASSET)):
                if not any(fnmatch.fnmatch(n, needs) for n in names):
                    rows.append(("UNKNOWN", f"--deep {label}: asset missing, not run"))
                    continue
                try:
                    rows.append(fn(a.tag, scratch))
                except (subprocess.SubprocessError, OSError, RuntimeError, tarfile.TarError) as e:
                    rows.append(("FAIL", f"--deep {label}: {e}"))
        finally:
            if a.keep:
                print(f"kept {scratch}")
            else:
                shutil.rmtree(scratch, ignore_errors=True)
    else:
        rows.append(("UNKNOWN", "assets not run (pass --deep to download and run the .deb engine and the web server)"))

    for status, text in rows:
        print(f"{status:8} {text}")
    fails = sum(1 for s, _ in rows if s == "FAIL")
    print(
        f"\n{a.tag}: {fails} FAIL, {sum(1 for s, _ in rows if s == 'WARN')} WARN, "
        f"{sum(1 for s, _ in rows if s == 'UNKNOWN')} UNKNOWN, {sum(1 for s, _ in rows if s == 'PASS')} PASS"
    )
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
