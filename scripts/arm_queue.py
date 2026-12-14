"""Experiment requests: an open pull request that adds or changes an arm is a request to run it.

    python3 scripts/arm_queue.py submit NAME                # commit arms/NAME, push, open a draft PR (the request)
    python3 scripts/arm_queue.py requests                   # every open request: arm, author, config or code, state
    python3 scripts/arm_queue.py run --pr N [--reviewed]    # pin the PR's commit, show it, ask for the go, queue it
    python3 scripts/arm_queue.py report --pr N              # post the last run's report on the PR again

Anyone can submit: no CI has to pass and nothing is merged. Only someone with the GPU runs `run`, and
every run asks for their go. A request that changes only `arm.toml` and `README.md` files is *config*:
it runs on current main with the PR's arm files copied in, and every command is built as an argument
list, never through a shell. Anything else is *code*: it runs at the PR's own commit and only with
`--reviewed`, because that code runs with the GPU owner's access. The run goes to the BLUT host queue
(`blut run`, detached under systemd); when it ends, the scorecard and the comparison with the arm's
`compare` go back to the PR as a comment. Records: `$KNIGHTLM_ARM_RECORDS`
(default /mnt/4tb/artifacts/KnightLM/keep/arm-requests). Standard library only (Python 3.11+).
"""

import argparse
import json
import os
import re
import subprocess
import sys
import time
from datetime import UTC, datetime
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import arm  # noqa: E402

ROOT = arm.ROOT
RECORDS = Path(os.environ.get("KNIGHTLM_ARM_RECORDS", "/mnt/4tb/artifacts/KnightLM/keep/arm-requests"))
WORKTREES = Path(os.environ.get("KNIGHTLM_ARM_WORKTREES", "/mnt/4tb/tmp/knightlm-worktrees"))
ARTIFACTS = "/mnt/4tb/artifacts/KnightLM/"
VENVS = "/mnt/4tb/venvs/"
ARM_PATH = re.compile(r"^arms/([a-z0-9][a-z0-9-]*)/([^/]+)$")
CONFIG_FILES = {"arm.toml", "README.md"}
RUN_NAME = re.compile(r"^[a-z0-9][a-z0-9._-]*$")
ENV_KEY = re.compile(r"^KNIGHTLM_[A-Z0-9_]+$")
VAR = re.compile(r"\$(?:\{([A-Za-z_][A-Za-z0-9_]*)\}|([A-Za-z_][A-Za-z0-9_]*))")
MARKER = "<!-- knightlm-arm-run -->"
LABEL = "experiment"


class Refused(Exception):
    pass


# ---- pure parts (tested without git, gh or blut) ------------------------------------------------


def classify(paths):
    """What a request changes: {"arms": arms whose arm.toml changes, "code": other files, "main": bool}."""
    arms, code, main = set(), [], False
    for path in paths:
        m = ARM_PATH.match(path)
        if not m or m.group(2) not in CONFIG_FILES:
            code.append(path)
            continue
        if m.group(1) == "main":
            main = True
        elif m.group(2) == "arm.toml":
            arms.add(m.group(1))
    return {"arms": sorted(arms), "code": sorted(code), "main": main}


def kind(info):
    return "main" if info["main"] else "code" if info["code"] else "config"


def expand(text, variables):
    """`$NAME` and `${NAME}` from `variables`; anything a shell would run is refused, not passed on."""
    if "$(" in text or "`" in text:
        raise Refused(f"{text!r}: command substitution; an arm's values are data, not shell")

    def sub(m):
        key = m.group(1) or m.group(2)
        if key not in variables:
            raise Refused(f"{text!r}: unknown variable ${key} (known: {', '.join(sorted(variables))})")
        return variables[key]

    previous = None
    while previous != text:  # $KNIGHTLM_BIN is "$PWD/..."
        previous, text = text, VAR.sub(sub, text)
    return text


def variables(worktree, checkout):
    out = dict(arm.SHELL_VARS)
    out["PWD"] = str(worktree)
    out["KNIGHTLM_BIN"] = str(Path(checkout) / "target/release/knightlm")
    return out


def vet(steps, run, variables_, roots):
    """(errors, attention, nodes): errors refuse the run, attention needs a person's read first.

    A node is {id, stage, step, run (argv), env, label, gpu}, with every variable expanded."""
    errors, attention, nodes = [], [], []
    if not RUN_NAME.match(run or ""):
        errors.append(f"run name {run!r}: lower-case letters, digits, dots, dashes; no slashes")
    allowed = (ARTIFACTS, VENVS, *(str(r).rstrip("/") + "/" for r in roots))

    def look(where, value):
        if re.search(r"(^|/)\.\.(/|$)", value):
            attention.append(f"{where}: {value} climbs out of its directory (..)")
        for token in re.findall(r"(?:^|[=\s])(/[^\s:]*)", value):
            if not token.startswith(allowed):
                attention.append(f"{where}: {token} is outside the artifacts, the venvs and the checkout")

    py = variables_["PY"]
    for i, step in enumerate(steps, 1):
        where = f"{step['stage']}: {step['step'] or i}"
        if step.get("optional"):
            continue
        if not step["module"].startswith("model."):
            errors.append(f"{where}: runs {step['module']}, not a model entry point")
            continue
        try:
            env = {}
            for key, value in step["env"].items():
                if not ENV_KEY.match(key):
                    errors.append(f"{where}: env {key}: an arm may set only KNIGHTLM_* variables")
                    continue
                env[key] = expand(value, variables_)
                look(f"{where} env {key}", env[key])
            args = [expand(a, variables_) for a in step["args"]]
        except Refused as e:
            errors.append(f"{where}: {e}")
            continue
        for a, b in zip(args, args[1:], strict=False):
            if a == "--predictor" and not b.startswith("model."):
                errors.append(f"{where}: predictor {b} is not in model/")
        for a in args:
            look(where, a)
        slug = re.sub(r"[^a-z0-9]+", "-", f"{step['stage']}-{step['step']}".lower()).strip("-")
        nodes.append(
            {
                "id": f"{len(nodes) + 1:02d}-{slug}"[:60],
                "stage": step["stage"],
                "step": step["step"],
                "run": [py, "-m", step["module"], *args],
                "env": env,
                "label": step.get("label"),
                "gpu": step.get("gpu", False),
            }
        )
    return errors, attention, nodes


def toml_str(value):
    return json.dumps(value, ensure_ascii=False)  # a JSON string is a TOML basic string


def dag(nodes, cwd):
    """The `blut run` command DAG (version 1): the steps in order, each after the one before."""
    lines = ["version = 1", "", "[defaults]", f"cwd = {toml_str(str(cwd))}", ""]
    for i, node in enumerate(nodes):
        lines.append("[[node]]")
        lines.append(f"id = {toml_str(node['id'])}")
        lines.append(f"label = {toml_str(node['stage'] + ': ' + (node['step'] or node['id']))}")
        lines.append("run = [" + ", ".join(toml_str(a) for a in node["run"]) + "]")
        if node["env"]:
            lines.append("env = { " + ", ".join(f"{k} = {toml_str(v)}" for k, v in node["env"].items()) + " }")
        if i:
            lines.append(f"after = [{toml_str(nodes[i - 1]['id'])}]")
        lines.append("")
    return "\n".join(lines)


def records_for(pr, records=None):
    records = RECORDS if records is None else records
    out = []
    for path in sorted(records.glob(f"pr-{pr}-*/request.json")):
        try:
            out.append(json.loads(path.read_text()))
        except (OSError, json.JSONDecodeError):
            continue
    return sorted(out, key=lambda r: r.get("queued_at", ""))


def state(pr, head, records=None):
    """`new`, or the last run's status, marked when the PR has commits that run did not see."""
    runs = records_for(pr, records)
    if not runs:
        return "new"
    last = runs[-1]
    status = last.get("status", "?")
    return status if last.get("sha") == head else f"{status} at {last.get('sha', '?')[:7]}; new commits"


def confirm(name, go, interactive):
    """The owner's go: `--go NAME`, or NAME typed at a terminal. Anything else queues nothing."""
    if go is not None:
        return go == name
    if not interactive:
        return False
    try:
        return input(f"Queue it? Type the arm name ({name}) to give the go: ").strip() == name
    except EOFError:
        return False


def newest_scorecard(label, since, keep):
    found = [p for p in Path(keep).glob(f"eval-{label}-*") if p.is_dir() and p.stat().st_mtime >= since - 1]
    # `eval-<run>-<stamp>` also matches `eval-<run>-base-<stamp>`: keep only a stamp after the label.
    found = [p for p in found if re.fullmatch(rf"eval-{re.escape(label)}-\d{{8}}T\d{{6}}Z", p.name)]
    return max(found, key=lambda p: p.name) if found else None


def job_id(log):
    """The BLUT job id from `blut run`'s output: its last line is `done <id>` when it succeeds."""
    ids = re.findall(r"\b(\d{8}-\d{6}-\d{6,9})\b", log)
    return ids[-1] if ids else None


def report_text(record, outcome, scorecards, comparison):
    sha = record["sha"][:7]
    lines = [MARKER, f"### Arm `{record['arm']}` at {sha}: {outcome}", ""]
    if record["mode"] == "config":
        where = f"on main {record['main_sha'][:7]} with this PR's arm files"
    else:
        where = "at this commit (a code request, read before it ran)"
    lines.append(
        f"Queued by {record['queued_by']} at {record['queued_at']}, ended {record.get('ended_at', '?')}, {where}. "
        f"BLUT job: `{record.get('job') or 'unknown'}`."
    )
    for label, path in scorecards.items():
        lines.append(f"- scorecard `{label}`: `{path or 'not written'}`")
    if comparison:
        lines += ["", f"Against `{record.get('compare')}` (B is this arm; no composite score):", "", "```"]
        lines += comparison.splitlines()[:80]
        lines += ["```"]
    elif record.get("compare_note"):
        lines += ["", record["compare_note"]]
    if record.get("failed_tail"):
        lines += ["", "<details><summary>end of the log</summary>", "", "```"]
        lines += record["failed_tail"].splitlines()[-40:]
        lines += ["```", "</details>"]
    lines += ["", "If this arm wins, promoting it is a separate PR that changes `arms/main` (arms/README.md)."]
    return "\n".join(lines) + "\n"


# ---- git, gh and blut ------------------------------------------------------------------------


def sh(*cmd, cwd=None, check=True, timeout=120, input_=None):
    result = subprocess.run(list(cmd), cwd=cwd or ROOT, capture_output=True, text=True, timeout=timeout, input=input_)
    if check and result.returncode != 0:
        raise Refused(f"{' '.join(cmd[:4])}...: {(result.stderr or result.stdout).strip()[-600:]}")
    return result.stdout


def gh_json(*args):
    return json.loads(sh("gh", *args, timeout=60))


def checkout():
    """The repository's main checkout: worktrees come and go, records name this one."""
    common = Path(sh("git", "rev-parse", "--path-format=absolute", "--git-common-dir").strip())
    return common.parent


def fetch_pr(pr):
    ref = f"refs/arm-requests/pr-{pr}"
    sh("git", "fetch", "-q", "origin", f"+pull/{pr}/head:{ref}", "+main:refs/arm-requests/main", timeout=120)
    return sh("git", "rev-parse", ref).strip(), sh("git", "rev-parse", "refs/arm-requests/main").strip()


def changed(sha, main_sha, kept_only=False):
    """The files the PR changes against main; `kept_only` leaves out the ones it deletes."""
    base = sh("git", "merge-base", main_sha, sha).strip()
    extra = ["--diff-filter=d"] if kept_only else []
    return [p for p in sh("git", "diff", "--name-only", *extra, base, sha).splitlines() if p]


def worktree_steps(wt, name):
    """Check the arm and read its steps with the worktree's own arm.py."""
    probe = (
        "import json, sys; sys.path.insert(0, 'scripts'); import arm; n = sys.argv[1]; e = arm.check(n);"
        "raw = arm.load(n); spec = arm.resolve(n);"
        "print(json.dumps({'errors': e, 'hypothesis': raw.get('hypothesis', ''), 'run': spec.get('run'),"
        "'compare': spec.get('compare'), 'diff': [] if e else arm.diff(n),"
        "'steps': [] if e else arm.run_steps(n),"
        "'compare_scorecard': (arm.resolve(spec['compare']).get('results', {}).get('scorecard')"
        " if spec.get('compare') not in (None, 'none', 'untrained', n) else None)}, default=str))"
    )
    out = subprocess.run([sys.executable, "-I", "-c", probe, name], cwd=wt, capture_output=True, text=True, timeout=60)
    if out.returncode != 0:
        tail = out.stderr.strip().splitlines()[-3:]
        raise Refused(f"cannot read arm {name} at this commit (rebase it on main?): {' / '.join(tail)}")
    return json.loads(out.stdout)


# ---- commands --------------------------------------------------------------------------------


def cmd_submit(args):
    name = args.name
    branch = sh("git", "branch", "--show-current").strip()
    if branch in ("", "main", "master"):
        raise Refused(f"on {branch or 'a detached HEAD'}: `just arm new {name}` makes the branch arm/{name}")
    errors = arm.check(name)
    if errors:
        raise Refused("the arm does not check:\n  " + "\n  ".join(errors))
    dirty = [line[3:] for line in sh("git", "status", "--porcelain").splitlines()]
    outside = [p for p in dirty if not p.startswith(f"arms/{name}/")]
    if outside:
        raise Refused(f"uncommitted files outside arms/{name}/: {', '.join(outside[:5])}; commit or stash them")
    if dirty:
        sh("git", "add", f"arms/{name}")
        sh("git", "commit", "-q", "-m", f"arm: {name}")
        print(f"committed arms/{name}/")
    sh("git", "push", "-q", "-u", "origin", "HEAD", timeout=120)
    existing = gh_json("pr", "list", "--head", branch, "--state", "open", "--json", "url")
    if existing:
        print(f"pushed; the request is {existing[0]['url']}")
        return 0
    raw = arm.load(name)
    lines = [f"**Hypothesis.** {raw.get('hypothesis', '')}", "", f"**Changes against `{raw.get('extends')}`:**", ""]
    lines += [f"- `{k}`: `{arm.short(a, 50)}` -> `{arm.short(b, 50)}`" for k, a, b in arm.diff(name)] or ["- none"]
    lines += [
        "",
        "An experiment request (arms/README.md#requests). Nothing here is merged; someone with the GPU runs",
        "`just arm run --pr <this PR>`, and the result comes back as a comment.",
    ]
    body = "\n".join(lines)
    base = ["pr", "create", "--draft", "--title", f"arm: {name}", "--body", body]
    result = subprocess.run(["gh", *base, "--label", LABEL], cwd=ROOT, capture_output=True, text=True, timeout=60)
    if result.returncode != 0:  # no right to label (a fork): the arm.toml in the diff is what marks a request
        result = subprocess.run(["gh", *base], cwd=ROOT, capture_output=True, text=True, timeout=60)
    if result.returncode != 0:
        raise Refused(f"gh pr create: {result.stderr.strip()}")
    print(f"request opened: {result.stdout.strip()}")
    return 0


def cmd_requests(args):
    prs = gh_json(
        "pr", "list", "--state", "open", "--limit", "200",
        "--json", "number,title,author,headRefOid,isDraft,files,url",
    )  # fmt: skip
    rows = []
    for pr in prs:
        info = classify([f["path"] for f in pr.get("files", [])])
        if not info["arms"] and not info["main"]:
            continue
        rows.append(
            {
                "pr": pr["number"],
                "arms": info["arms"] or ["main"],
                "author": pr["author"]["login"],
                "kind": kind(info),
                "commit": pr["headRefOid"][:7],
                "state": state(pr["number"], pr["headRefOid"]),
                "title": pr["title"],
                "url": pr["url"],
            }
        )
    if args.json:
        print(json.dumps(rows, indent=2))
        return 0
    if not rows:
        print("no open requests (a request is an open PR that changes arms/<name>/arm.toml)")
        return 0
    print(f"{'PR':>5}  {'arm':<18} {'author':<16} {'kind':<7} {'commit':<8} state")
    for r in rows:
        print(f"{r['pr']:>5}  {','.join(r['arms']):<18} {r['author']:<16} {r['kind']:<7} {r['commit']:<8} {r['state']}")
        print(f"       {arm.short(r['title'], 90)}")
    print(
        "\n`just arm run --pr N` shows a request in full and asks for the go; `main` changes are promotions, not runs."
    )
    return 0


def cmd_run(args):
    pr = args.pr
    meta = gh_json("pr", "view", str(pr), "--json", "number,title,author,headRefOid,url,state")
    if meta["state"] != "OPEN":
        raise Refused(f"PR #{pr} is {meta['state'].lower()}")
    sha, main_sha = fetch_pr(pr)
    if sha != meta["headRefOid"]:
        raise Refused(f"PR #{pr} moved while fetching ({sha[:7]} vs {meta['headRefOid'][:7]}); run it again")
    info = classify(changed(sha, main_sha))
    mode = kind(info)
    if mode == "main":
        raise Refused(f"PR #{pr} changes arms/main: that is a promotion, reviewed and merged, not run from here")
    if not info["arms"]:
        raise Refused(f"PR #{pr} changes no arms/<name>/arm.toml, so it requests nothing")
    name = args.arm or (info["arms"][0] if len(info["arms"]) == 1 else None)
    if name not in info["arms"]:
        raise Refused(f"PR #{pr} changes several arms ({', '.join(info['arms'])}); pick one with --arm")
    if mode == "code" and not args.reviewed:
        raise Refused(
            f"PR #{pr} changes code, which would run with your access:\n  "
            + "\n  ".join(info["code"][:20])
            + f"\nRead it (`git diff {main_sha[:7]}...{sha[:7]}`), then run again with --reviewed."
        )

    tag = f"pr-{pr}-{sha[:7]}"
    done = [r for r in records_for(pr) if r.get("sha") == sha]
    if done and not args.again:
        raise Refused(f"{tag} was already queued ({done[-1].get('status')}); pass --again to run it once more")
    if done:
        tag += datetime.now(UTC).strftime("-%Y%m%dT%H%M%SZ")
    wt = WORKTREES / f"arm-{tag}"
    record_dir = RECORDS / tag
    dag_file = WORKTREES / f"arm-{tag}.dag.toml"
    if wt.exists():
        sh("git", "worktree", "remove", "--force", str(wt), check=False)
    wt.parent.mkdir(parents=True, exist_ok=True)
    if mode == "config":  # current main plus the PR's arm files: experiments run on today's code
        sh("git", "worktree", "add", "-q", "--detach", str(wt), main_sha)
        arm_files = [p for p in changed(sha, main_sha, kept_only=True) if ARM_PATH.match(p)]
        sh("git", "checkout", sha, "--", *arm_files, cwd=wt)
    else:
        sh("git", "worktree", "add", "-q", "--detach", str(wt), sha)

    try:
        probe = worktree_steps(wt, name)
        if probe["errors"]:
            raise Refused(f"arm {name} does not check:\n  " + "\n  ".join(probe["errors"]))
        vars_ = variables(wt, checkout())
        errors, attention, nodes = vet(probe["steps"], probe["run"], vars_, (wt, checkout()))
        if errors:
            raise Refused("refused:\n  " + "\n  ".join(errors))
        skipped = [s["step"] for s in probe["steps"] if s.get("optional")]

        print(f"PR #{pr}  {meta['title']}  by {meta['author']['login']}\n{meta['url']}")
        print(f"commit      {sha[:7]} (pinned: later pushes are not part of this run)")
        where = f"main {main_sha[:7]} + the PR's arm files" if mode == "config" else f"the PR's commit {sha[:7]}"
        print(f"runs on     {where}   [{mode}]")
        print(f"hypothesis  {probe['hypothesis']}")
        print(f"run name    {probe['run']}   compare: {probe['compare']}")
        print("changes against its parent:")
        for key, before, after in probe["diff"] or [("(none)", "", "")]:
            print(f"  {key}: {arm.short(before, 50)} -> {arm.short(after, 50)}")
        print("steps:")
        for node in nodes:
            env = " ".join(f"{k}={v}" for k, v in node["env"].items())
            print(
                f"  {node['id']}{'  (GPU)' if node['gpu'] else ''}\n    {env + ' ' if env else ''}{' '.join(node['run'])}"
            )
        if skipped:
            print(f"skipped (optional): {', '.join(skipped)}")
        if attention:
            print("needs a read:\n  " + "\n  ".join(attention))
            if not args.reviewed:
                raise Refused("paths outside the usual places; read them, then run again with --reviewed")

        dag_file.write_text(dag(nodes, wt))
        sh("blut", "run", "--dry-run", str(dag_file), timeout=60)  # the same typecheck the run gets
        if args.dry_run:
            sh("git", "worktree", "remove", "--force", str(wt), check=False)
            dag_file.unlink(missing_ok=True)
            print("\ndry run: everything checks and the DAG typechecks; nothing queued")
            return 0
        if not confirm(name, args.go, sys.stdin.isatty()):
            raise Refused("no go given; nothing queued")
    except Refused:
        sh("git", "worktree", "remove", "--force", str(wt), check=False)
        dag_file.unlink(missing_ok=True)
        raise
    record_dir.mkdir(parents=True, exist_ok=True)
    dag_file.replace(record_dir / "dag.toml")

    unit = f"knightlm-arm-{tag}"
    record = {
        "pr": pr,
        "url": meta["url"],
        "author": meta["author"]["login"],
        "arm": name,
        "sha": sha,
        "main_sha": main_sha,
        "mode": mode,
        "run": probe["run"],
        "compare": probe["compare"],
        "compare_scorecard": probe["compare_scorecard"],
        "labels": [n["label"] for n in nodes if n["label"]],
        "worktree": str(wt),
        "checkout": str(checkout()),
        "unit": unit,
        "record": str(record_dir),
        "queued_by": sh("git", "config", "user.name").strip() or os.environ.get("USER", "?"),
        "queued_at": datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "status": "queued",
    }
    (record_dir / "request.json").write_text(json.dumps(record, indent=2) + "\n")
    sh(
        "systemd-run", "--user", "--quiet", "--collect", f"--unit={unit}", f"--working-directory={wt}",
        f"--setenv=PATH={os.environ.get('PATH', '')}",
        sys.executable, str(Path(__file__).resolve()), "launch", str(record_dir),
    )  # fmt: skip
    comment(pr, f"{MARKER}\nQueued arm `{name}` at {sha[:7]} ({mode}) on the BLUT host queue; the result comes here.\n")
    print(f"\nqueued: systemd unit {unit}; record {record_dir}")
    print(f"follow it: `journalctl --user -u {unit} -f` or `blut queue view`")
    return 0


def comment(pr, body):
    result = subprocess.run(
        ["gh", "pr", "comment", str(pr), "--body-file", "-"], cwd=ROOT, input=body, capture_output=True, text=True,
        timeout=60,
    )  # fmt: skip
    if result.returncode != 0:
        print(f"warning: could not comment on PR #{pr}: {result.stderr.strip()}", file=sys.stderr)
    return result.returncode == 0


def cmd_launch(args):
    """Run by the systemd unit: the queued DAG, then the scorecards, the comparison and the PR comment."""
    record_dir = Path(args.record)
    path = record_dir / "request.json"
    record = json.loads(path.read_text())
    record["status"] = "running"
    record["started_at"] = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
    path.write_text(json.dumps(record, indent=2) + "\n")
    start = time.time()
    log = record_dir / "run.log"
    with log.open("w") as out:
        code = subprocess.run(
            ["blut", "run", "--class", "batch", str(record_dir / "dag.toml")], stdout=out, stderr=subprocess.STDOUT
        ).returncode
    text = re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace"))  # no terminal colours in a comment
    record["job"] = job_id(text)
    record["ended_at"] = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
    keep = arm.SHELL_VARS["K"]
    scorecards = {label: newest_scorecard(label, start, keep) for label in record["labels"]}
    comparison = None
    if code == 0 and record["labels"]:
        mine = scorecards.get(record["run"])
        if record["compare"] == "untrained":
            theirs = scorecards.get(f"{record['run']}-base")
        elif record.get("compare_scorecard"):
            theirs = Path(keep) / record["compare_scorecard"].removeprefix("keep/")
        else:
            theirs = None
            record["compare_note"] = (
                f"No comparison: `{record['compare']}` has no recorded scorecard."
                if record["compare"] not in (None, "none")
                else 'No comparison: the arm sets `compare = "none"`.'
            )
        if mine and theirs:
            py = arm.SHELL_VARS["PY"]
            result = subprocess.run(
                [py, "-m", "model.eval.compare", "--allow-prompt-mismatch", str(theirs), str(mine)],
                cwd=record["worktree"], capture_output=True, text=True, timeout=600,
            )  # fmt: skip
            comparison = (result.stdout + result.stderr).strip()
    record["status"] = "done" if code == 0 else "failed"
    if code != 0:
        record["failed_tail"] = "\n".join(text.splitlines()[-40:])
    record["scorecards"] = {k: str(v) if v else None for k, v in scorecards.items()}
    report = report_text(record, "done" if code == 0 else f"failed (exit {code})", record["scorecards"], comparison)
    (record_dir / "report.md").write_text(report)
    record["reported"] = comment(record["pr"], report)
    if code == 0:  # a failed run keeps its worktree for a look; the 14-day sweep collects it
        subprocess.run(["git", "worktree", "remove", "--force", record["worktree"]], cwd=record["checkout"])
    path.write_text(json.dumps(record, indent=2) + "\n")
    return code


def cmd_report(args):
    runs = records_for(args.pr)
    if not runs:
        raise Refused(f"no run recorded for PR #{args.pr} under {RECORDS}")
    last = runs[-1]
    report = Path(last.get("record", RECORDS / f"pr-{args.pr}-{last['sha'][:7]}")) / "report.md"
    if not report.exists():
        raise Refused(f"the last run ({last['sha'][:7]}) is {last.get('status')}; it has no report yet")
    return 0 if comment(args.pr, report.read_text()) else 1


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    s = sub.add_parser("submit", help="commit arms/NAME, push it and open a draft PR: the request")
    s.add_argument("name")
    s.set_defaults(func=cmd_submit)
    r = sub.add_parser("requests", help="every open request")
    r.add_argument("--json", action="store_true")
    r.set_defaults(func=cmd_requests)
    q = sub.add_parser("run", help="show a request in full, ask for the go, queue it")
    q.add_argument("--pr", type=int, required=True)
    q.add_argument("--arm", help="the arm to run, when the PR changes several")
    q.add_argument("--reviewed", action="store_true", help="you read the code and paths it flags")
    q.add_argument("--go", metavar="NAME", help="the go without a prompt: the arm's name")
    q.add_argument("--dry-run", action="store_true", help="check and show everything, queue nothing")
    q.add_argument("--again", action="store_true", help="run a commit that already ran")
    q.set_defaults(func=cmd_run)
    t = sub.add_parser("report", help="post the last run's report on the PR again")
    t.add_argument("--pr", type=int, required=True)
    t.set_defaults(func=cmd_report)
    launch = sub.add_parser("launch", help=argparse.SUPPRESS)  # the systemd unit's entry point
    launch.add_argument("record")
    launch.set_defaults(func=cmd_launch)
    args = p.parse_args(argv)
    try:
        return args.func(args)
    except Refused as e:
        print(f"error: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
