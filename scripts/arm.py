"""Arms: one folder per training experiment, each written as its parent plus what it changes.

    python3 scripts/arm.py list                      # every arm: status, parent, eval suite, hypothesis
    python3 scripts/arm.py show NAME                 # the resolved recipe, the diff against the parent, the commands
    python3 scripts/arm.py check [NAME ...]          # validate (all arms by default); exit 1 on any error
    python3 scripts/arm.py new NAME [--from PARENT]  # scaffold arms/NAME from PARENT (default main)

    python3 scripts/arm.py submit NAME               # open the arm's PR: a request to run it
    python3 scripts/arm.py requests                  # open requests
    python3 scripts/arm.py run --pr N                # queue a request on BLUT, after the owner's go
    python3 scripts/arm.py report --pr N             # post a run's result on its PR again

`arms/main` is the full recipe of the current best arm; every other arm `extends` main or another arm
and lists only what differs. The format and the rules are in arms/README.md. list, show, check and new
run nothing; submit, requests, run and report live in scripts/arm_queue.py. Standard library only.
"""

import argparse
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ARMS = ROOT / "arms"

STATUSES = ("main", "proposed", "queued", "running", "done", "promoted", "rejected")
# Keys that describe one arm and are never inherited from its parent.
OWN = {"name", "extends", "status", "owner", "hypothesis", "results", "run", "compare"}
SCHEMA = {
    "": {
        "name",
        "extends",
        "status",
        "owner",
        "hypothesis",
        "compare",
        "run",
        "data",
        "view",
        "model",
        "train",
        "eval",
        "results",
    },
    "data": {"corpus", "rows", "build"},
    "view": {"kind"},
    "model": {"base", "modules"},
    "train": {"hp", "steps"},
    "train.hp": {"batch_size", "grad_accum", "seq_len", "lr", "rank", "alpha", "seed", "max_steps"},
    "eval": {"suite", "predictor", "env", "extra", "steps", "suites"},
    "results": {"scorecard", "run", "summary"},
}
STEP_KEYS = {"name", "module", "args", "hp", "gpu", "optional", "env", "note"}
SUITE_KEYS = {"args", "note"}
HP_FLAGS = {
    "batch_size": "--batch-size",
    "grad_accum": "--grad-accum",
    "seq_len": "--seq-len",
    "lr": "--lr",
    "rank": "--rank",
    "alpha": "--alpha",
    "seed": "--seed",
    "max_steps": "--max-steps",
}
# What an evaluation measures on belongs to main's suites: an arm may not set these itself.
LOCKED_EVAL_FLAGS = {
    "--rows",
    "--corpus",
    "--oracles",
    "--games",
    "--game-mode",
    "--no-stockfish",
    "--tactics",
    "--no-tactics",
    "--depth",
    "--opponent-depth",
    "--max-plies",
    "--maia-rating",
    "--prompt-kind",
    "--out-root",
}
EVAL_MODULE = "model.eval.run"
SHELL_VARS = {
    "C": "/mnt/4tb/artifacts/KnightLM/expire/corpus",
    "R": "/mnt/4tb/artifacts/KnightLM/expire/runs",
    "K": "/mnt/4tb/artifacts/KnightLM/keep",
    "BASE": "/mnt/4tb/artifacts/KnightLM/expire/models/smolvlm-500m-a7da5b98",
    "PY": "/mnt/4tb/venvs/blut-hf-image-text/bin/python",
    "KNIGHTLM_BIN": "/mnt/4tb/venvs/blut-hf-image-text/bin/knightlm",  # the knightlm-tools wheel in $PY's venv
}
PLACEHOLDER = re.compile(r"\{([a-z0-9_.:-]+)\}")


class ArmError(Exception):
    pass


# ---- loading and resolving -------------------------------------------------------------------


def names(arms_dir=ARMS):
    return sorted(p.parent.name for p in arms_dir.glob("*/arm.toml") if not p.parent.name.startswith("_"))


def load(name, arms_dir=ARMS):
    path = arms_dir / name / "arm.toml"
    if not path.is_file():
        raise ArmError(f"no arm {name!r} ({path.relative_to(arms_dir.parent)} is missing)")
    try:
        return tomllib.loads(path.read_text())
    except tomllib.TOMLDecodeError as e:
        raise ArmError(f"{name}: arm.toml does not parse: {e}") from e


def merge(parent, child):
    """Tables merge key by key; anything else (scalars, lists, arrays of steps) is replaced whole."""
    out = dict(parent)
    for key, value in child.items():
        if isinstance(value, dict) and isinstance(out.get(key), dict):
            out[key] = merge(out[key], value)
        else:
            out[key] = value
    return out


def chain(name, arms_dir=ARMS):
    """[name, parent, ..., main]."""
    seen = [name]
    raw = load(name, arms_dir)
    while name != "main":
        parent = raw.get("extends")
        if not parent:
            raise ArmError(f"{seen[-1]}: every arm but main needs `extends`")
        if parent in seen:
            raise ArmError(f"{seen[0]}: `extends` loops: {' -> '.join([*seen, parent])}")
        seen.append(parent)
        name, raw = parent, load(parent, arms_dir)
    return seen


def resolve(name, arms_dir=ARMS):
    """The full recipe of an arm: its ancestors' fields, minus their own identity, with its own on top."""
    spec = {}
    for ancestor in reversed(chain(name, arms_dir)):
        raw = load(ancestor, arms_dir)
        inherited = {k: v for k, v in spec.items() if k not in OWN}
        spec = merge(inherited, raw)
    spec.setdefault("run", name)
    spec.setdefault("compare", "main")
    return spec


# ---- validation ------------------------------------------------------------------------------


def module_source(module):
    """The source file a `python -m module` runs, or None when it is not a model entry point."""
    if not module.startswith("model."):
        return None
    base = ROOT / module.replace(".", "/")
    for path in (base.with_suffix(".py"), base / "__main__.py"):
        if path.is_file():
            text = path.read_text()
            if path.name == "__main__.py" or re.search(r"^if __name__ == ['\"]__main__['\"]", text, re.M):
                return text
    return None


def flags(args):
    return [a.split("=", 1)[0] for a in args if isinstance(a, str) and a.startswith("--")]


def check_keys(where, table, allowed, errors):
    for key in table:
        if key not in allowed:
            errors.append(f"{where}: unknown key `{key}` (allowed: {', '.join(sorted(allowed))})")


def check_step(name, where, step, errors):
    if not isinstance(step, dict):
        errors.append(f"{name}: {where} must be a table")
        return
    check_keys(f"{name}: {where}", step, STEP_KEYS, errors)
    module = step.get("module", "")
    source = module_source(module)
    if source is None:
        errors.append(f"{name}: {where} runs `{module}`, which is not a model entry point (docs/README.md)")
        return
    args = step.get("args", [])
    if not isinstance(args, list) or not all(isinstance(a, str) for a in args):
        errors.append(f"{name}: {where}.args must be a list of strings")
        return
    for flag in flags(args):
        if f'"{flag}"' not in source:
            errors.append(f"{name}: {where} passes {flag}, which `{module}` does not accept")
    if module == EVAL_MODULE:
        errors.append(
            f"{name}: {where} runs {EVAL_MODULE} directly; use `[eval] suite` so main's evaluation settings apply"
        )
    if "--eval-arg" in flags(args) or "--baseline" in flags(args):
        errors.append(f"{name}: {where} evaluates inside training; pass --no-eval and let `[eval]` score the arm")


def check(name, arms_dir=ARMS):
    """Every problem with one arm, as messages; an empty list means it is valid."""
    errors = []
    try:
        raw = load(name, arms_dir)
        spec = resolve(name, arms_dir)
    except ArmError as e:
        return [str(e)]
    check_keys(name, raw, SCHEMA[""], errors)
    for section in ("data", "view", "model", "train", "eval", "results"):
        if section in raw and not isinstance(raw[section], dict):
            errors.append(f"{name}: [{section}] must be a table")
        elif section in raw:
            check_keys(f"{name}: [{section}]", raw[section], SCHEMA[section], errors)
    check_keys(f"{name}: [train.hp]", raw.get("train", {}).get("hp", {}), SCHEMA["train.hp"], errors)
    if errors:
        return errors

    if raw.get("name") != name:
        errors.append(f"{name}: `name` must be {name!r}, the folder's name")
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", name):
        errors.append(f"{name}: arm names are lower-case letters, digits and dashes")
    status = raw.get("status")
    if status not in STATUSES:
        errors.append(f"{name}: status {status!r} is not one of {', '.join(STATUSES)}")
    if (name == "main") != (status == "main"):
        errors.append(f"{name}: only the arm `main` has status `main`")
    if name == "main" and "extends" in raw:
        errors.append("main: main is the root; it extends nothing")
    hypothesis = raw.get("hypothesis", "")
    if not hypothesis or hypothesis.startswith("TODO"):
        errors.append(f"{name}: write the hypothesis: what this arm changes and what it should improve")
    if name != "main" and "suites" in raw.get("eval", {}):
        errors.append(f"{name}: evaluation suites are defined only in main; pick one with `[eval] suite`")

    # Data, view, model.
    if not spec.get("data", {}).get("corpus") and spec.get("eval", {}).get("suite") != "none":
        errors.append(f"{name}: [data] corpus is required")
    kind = spec.get("view", {}).get("kind")
    if kind is not None:
        sys.path.insert(0, str(ROOT))
        from model.prompt import PLAY_KINDS

        if kind not in PLAY_KINDS:
            errors.append(
                f"{name}: view kind {kind!r} is not a prompt kind in model/prompt.py ({', '.join(PLAY_KINDS)})"
            )
    base = spec.get("model", {}).get("base")
    if base is not None:
        sys.path.insert(0, str(ROOT))
        from model.train.bases import BASES

        if base not in BASES:
            errors.append(f"{name}: base {base!r} is not in model/train/bases.py ({', '.join(sorted(BASES))})")

    # Steps.
    for section, steps in (
        ("data.build", spec.get("data", {}).get("build", [])),
        ("train.steps", spec.get("train", {}).get("steps", [])),
    ):
        if not isinstance(steps, list):
            errors.append(f"{name}: [{section}] must be an array of steps ([[{section}]])")
            continue
        seen = set()
        for i, step in enumerate(steps):
            label = step.get("name", str(i)) if isinstance(step, dict) else str(i)
            if label in seen:
                errors.append(f"{name}: two {section} steps are named {label!r}")
            seen.add(label)
            check_step(name, f"{section}[{label}]", step, errors)
    if not spec.get("train", {}).get("steps"):
        errors.append(f"{name}: [[train.steps]] is empty")

    # Evaluation.
    ev = spec.get("eval", {})
    check_keys(f"{name}: [eval] (resolved)", ev, SCHEMA["eval"], errors)
    suites = resolve("main", arms_dir).get("eval", {}).get("suites", {}) if name != "main" else ev.get("suites", {})
    for suite_name, suite in suites.items():
        check_keys(f"main: [eval.suites.{suite_name}]", suite, SUITE_KEYS, errors)
    suite = ev.get("suite")
    if suite != "none" and suite not in suites:
        errors.append(
            f"{name}: eval suite {suite!r} is not one of main's suites ({', '.join(sorted(suites))}) or `none`"
        )
    if suite != "none":
        if module_source(EVAL_MODULE) is None:
            errors.append(f"{name}: {EVAL_MODULE} is missing")
        if not ev.get("predictor"):
            errors.append(f"{name}: [eval] predictor is required for suite {suite!r}")
        for flag in flags(ev.get("extra", [])):
            if flag in LOCKED_EVAL_FLAGS:
                errors.append(f"{name}: [eval] extra sets {flag}, which main's suite decides")
            elif f'"{flag}"' not in (module_source(EVAL_MODULE) or ""):
                errors.append(f"{name}: [eval] extra passes {flag}, which {EVAL_MODULE} does not accept")
    for i, step in enumerate(ev.get("steps", [])):
        check_step(name, f"eval.steps[{step.get('name', i) if isinstance(step, dict) else i}]", step, errors)

    compare = spec.get("compare")
    if compare not in ("none", "untrained"):
        if compare not in names(arms_dir):
            errors.append(f"{name}: compare {compare!r} is not an arm, `untrained` or `none`")
        elif compare != name and suite != "none":
            other = resolve(compare, arms_dir).get("eval", {}).get("suite")
            if other != suite:
                errors.append(f"{name}: compare {compare!r} is scored on suite {other!r}, this arm on {suite!r}")

    # Every placeholder resolves.
    if not errors:
        try:
            commands(name, arms_dir)
        except ArmError as e:
            errors.append(str(e))
    return errors


# ---- rendering -------------------------------------------------------------------------------


def lookup(spec, dotted):
    value = spec
    for part in dotted.split("."):
        if not isinstance(value, dict) or part not in value:
            raise KeyError(dotted)
        value = value[part]
    if isinstance(value, (dict, list)):
        raise KeyError(dotted)
    return str(value)


def scorecard(arm, arms_dir=ARMS):
    spec = resolve(arm, arms_dir)
    recorded = spec.get("results", {}).get("scorecard")
    return f"$K/{recorded.removeprefix('keep/')}" if recorded else f"$K/eval-{spec['run']}-<stamp>"


def fill(text, spec, name, arms_dir=ARMS):
    def sub(match):
        key = match.group(1)
        if key == "run":
            return spec["run"]
        if key.startswith("run:"):
            return resolve(key[4:], arms_dir)["run"]
        if key.startswith("scorecard:"):
            return scorecard(key[10:], arms_dir)
        try:
            return lookup(spec, key)
        except KeyError:
            raise ArmError(f"{name}: placeholder {{{key}}} does not resolve") from None

    try:
        return PLACEHOLDER.sub(sub, text)
    except ArmError:
        raise
    except Exception as e:  # an arm named in {run:x} that does not exist
        raise ArmError(f"{name}: {e}") from e


def quote(arg):
    return arg if re.fullmatch(r"[\w@%+=:,./$<>{}()-]+", arg) else "'" + arg.replace("'", "'\\''") + "'"


def step_parts(step, spec, name, arms_dir=ARMS):
    """(env, module, args) of one step, placeholders filled; `$VAR`s are left for the caller to expand."""
    args = [fill(a, spec, name, arms_dir) for a in step.get("args", [])]
    if step.get("hp"):
        source = module_source(step["module"]) or ""
        for key, flag in HP_FLAGS.items():
            value = spec.get("train", {}).get("hp", {}).get(key)
            if value is not None and f'"{flag}"' in source and flag not in flags(args):
                args += [flag, str(value)]
        rows = spec.get("data", {}).get("rows")
        if rows is not None and '"--rows"' in source and "--rows" not in flags(args):
            args += ["--rows", str(rows)]
    if step.get("gpu") and '"--gpu"' in (module_source(step["module"]) or ""):
        args.append("--gpu")  # `gpu = true` marks a GPU step; trainers with a preflight launch only with --gpu
    env = {k: fill(str(v), spec, name, arms_dir) for k, v in step.get("env", {}).items()}
    return env, step["module"], args


def render(env, module, args):
    line = " ".join(["$PY", "-m", module, *(quote(a) for a in args)])
    return f"{' '.join(f'{k}={v}' for k, v in env.items())} {line}".strip()


def step_command(step, spec, name, arms_dir=ARMS):
    return render(*step_parts(step, spec, name, arms_dir))


def eval_parts(spec, name, label, env_override=None, arms_dir=ARMS):
    """(env, module, args) of the arm's evaluation under `label`."""
    ev = spec["eval"]
    suite = resolve("main", arms_dir)["eval"]["suites"][ev["suite"]]
    args = ["--predictor", ev["predictor"], "--label", label]
    args += [fill(a, spec, name, arms_dir) for a in suite.get("args", [])]
    args += [fill(a, spec, name, arms_dir) for a in ev.get("extra", [])]
    env = {k: fill(str(v), spec, name, arms_dir) for k, v in ev.get("env", {}).items()}
    env.update(env_override or {})
    return env, EVAL_MODULE, args


def eval_command(spec, name, label, env_override=None, arms_dir=ARMS):
    return render(*eval_parts(spec, name, label, env_override, arms_dir))


def run_steps(name, arms_dir=ARMS):
    """The steps a run executes, in order, as dicts: stage, step, env, module, args, gpu, label.

    The same steps `commands` prints, minus the comparison: a comparison needs the scorecard the
    evaluation writes, which has a time stamp in its name, so the runner does it after the run.
    `label` is set on evaluation steps: the scorecard lands in `$K/eval-<label>-<stamp>/`.
    """
    spec = resolve(name, arms_dir)
    out = []
    for stage, steps in (
        ("data", spec.get("data", {}).get("build", [])),
        ("train", spec.get("train", {}).get("steps", [])),
    ):
        for step in steps:
            env, module, args = step_parts(step, spec, name, arms_dir)
            out.append(
                {
                    "stage": stage,
                    "step": step.get("name", ""),
                    "env": env,
                    "module": module,
                    "args": args,
                    "gpu": bool(step.get("gpu")),
                    "optional": bool(step.get("optional")),
                    "label": None,
                }
            )
    ev = spec.get("eval", {})
    if ev.get("suite", "none") != "none":
        if spec.get("compare") == "untrained":
            label = f"{spec['run']}-base"
            env, module, args = eval_parts(spec, name, label, dict.fromkeys(ev.get("env", {}), ""), arms_dir)
            out.append(
                {
                    "stage": "eval",
                    "step": "untrained",
                    "env": env,
                    "module": module,
                    "args": args,
                    "gpu": True,
                    "optional": False,
                    "label": label,
                }
            )
        env, module, args = eval_parts(spec, name, spec["run"], None, arms_dir)
        out.append(
            {
                "stage": "eval",
                "step": ev["suite"],
                "env": env,
                "module": module,
                "args": args,
                "gpu": True,
                "optional": False,
                "label": spec["run"],
            }
        )
    for step in ev.get("steps", []):
        env, module, args = step_parts(step, spec, name, arms_dir)
        out.append(
            {
                "stage": "eval",
                "step": step.get("name", ""),
                "env": env,
                "module": module,
                "args": args,
                "gpu": bool(step.get("gpu")),
                "optional": bool(step.get("optional")),
                "label": None,
            }
        )
    return out


def commands(name, arms_dir=ARMS):
    """[(stage, step name, command, note)] in run order."""
    spec = resolve(name, arms_dir)
    out = []
    for stage, steps in (
        ("data", spec.get("data", {}).get("build", [])),
        ("train", spec.get("train", {}).get("steps", [])),
    ):
        for step in steps:
            note = ("optional; " if step.get("optional") else "") + fill(step.get("note", ""), spec, name, arms_dir)
            out.append((stage, step.get("name", ""), step_command(step, spec, name, arms_dir), note.strip("; ")))
    ev = spec.get("eval", {})
    if ev.get("suite", "none") != "none":
        compare = spec.get("compare")
        if compare == "untrained":
            blank = dict.fromkeys(ev.get("env", {}), "")
            out.append(
                (
                    "eval",
                    "untrained",
                    eval_command(spec, name, f"{spec['run']}-base", blank, arms_dir),
                    "the base with no adapter, same suite",
                )
            )
        out.append(
            (
                "eval",
                ev["suite"],
                eval_command(spec, name, spec["run"], None, arms_dir),
                f"suite `{ev['suite']}` from main",
            )
        )
        mine = (
            scorecard(name, arms_dir) if spec.get("results", {}).get("scorecard") else f"$K/eval-{spec['run']}-<stamp>"
        )
        if compare not in ("none", name):
            theirs = f"$K/eval-{spec['run']}-base-<stamp>" if compare == "untrained" else scorecard(compare, arms_dir)
            suite_args = resolve("main", arms_dir)["eval"]["suites"][ev["suite"]].get("args", [])
            other_kind = resolve(compare, arms_dir).get("view", {}).get("kind") if compare != "untrained" else None
            # The flag is needed only where the scorecard records the prompt kind (suites that pass --prompt-kind).
            mismatch = "--prompt-kind" in suite_args and other_kind not in (None, spec.get("view", {}).get("kind"))
            flag = "--allow-prompt-mismatch " if mismatch else ""
            out.append(
                ("compare", compare, f"$PY -m model.eval.compare {flag}{theirs} {mine}", "axis by axis, no composite")
            )
    for step in ev.get("steps", []):
        out.append(
            (
                "eval",
                step.get("name", ""),
                step_command(step, spec, name, arms_dir),
                fill(step.get("note", ""), spec, name, arms_dir),
            )
        )
    return out


def flatten(table, prefix=""):
    out = {}
    for key, value in table.items():
        path = f"{prefix}{key}"
        if isinstance(value, dict):
            out.update(flatten(value, path + "."))
        else:
            out[path] = value
    return out


def diff(name, arms_dir=ARMS):
    """[(key, parent value, own value)] for every inherited field the arm changes."""
    if name == "main":
        return []
    parent = resolve(load(name, arms_dir)["extends"], arms_dir)
    mine = flatten({k: v for k, v in resolve(name, arms_dir).items() if k not in OWN})
    theirs = flatten({k: v for k, v in parent.items() if k not in OWN})
    return [(k, theirs.get(k), mine.get(k)) for k in sorted(set(mine) | set(theirs)) if mine.get(k) != theirs.get(k)]


def code_files(name, arms_dir=ARMS):
    return sorted(p.name for p in (arms_dir / name).iterdir() if p.suffix == ".py")


# ---- commands --------------------------------------------------------------------------------


def short(value, width=70):
    text = json.dumps(value) if not isinstance(value, str) else value
    return text if len(text) <= width else text[: width - 3] + "..."


def cmd_list(args):  # noqa: ARG001
    rows = []
    for name in names():
        raw = load(name)
        spec = resolve(name)
        rows.append(
            (
                name,
                raw.get("status", "?"),
                raw.get("extends", "-"),
                spec.get("eval", {}).get("suite", "-"),
                short(raw.get("hypothesis", ""), 60),
            )
        )
    widths = [max(len(r[i]) for r in rows + [("arm", "status", "extends", "suite", "")]) for i in range(4)]
    print(
        "  ".join(h.ljust(w) for h, w in zip(("arm", "status", "extends", "suite"), widths, strict=True))
        + "  hypothesis"
    )
    for r in rows:
        print("  ".join(c.ljust(w) for c, w in zip(r[:4], widths, strict=True)) + "  " + r[4])
    return 0


def cmd_show(args):
    name = args.name
    errors = check(name)
    raw = load(name)
    spec = resolve(name)
    print(f"# arm {name}  ({raw.get('status')}; {' -> '.join(chain(name))})")
    print(f"hypothesis: {raw.get('hypothesis', '')}")
    if raw.get("owner"):
        print(f"owner:      {raw['owner']}")
    results = raw.get("results", {})
    if results:
        print("results:")
        for key, value in results.items():
            print(f"  {key}: {value}")
    files = code_files(name)
    if files:
        print(f"code:       {', '.join(files)} (arm code: the owner reviews it before it runs)")
    if name != "main":
        print(f"\n## changes against {raw.get('extends')}")
        for key, before, after in diff(name):
            print(f"  {key}: {short(before, 50)} -> {short(after, 50)}")
    print("\n## resolved recipe")
    for key, value in flatten({k: v for k, v in spec.items() if k not in OWN | {"eval"}}).items():
        print(f"  {key} = {short(value, 100)}")
    ev = spec.get("eval", {})
    for key in ("suite", "predictor", "env", "extra"):
        if key in ev:
            print(f"  eval.{key} = {short(ev[key], 100)}")
    print("\n## commands (nothing here runs them; a GPU step needs the owner's go)")
    print("  " + " ".join(f"{k}={v}" for k, v in SHELL_VARS.items()))
    for stage, step, line, note in commands(name) if not errors else []:
        print(f"\n  # {stage}: {step}" + (f"  ({note})" if note else ""))
        print(f"  {line}")
    if errors:
        print("\n## errors")
        for e in errors:
            print(f"  {e}")
        return 1
    return 0


def cmd_check(args):
    targets = args.names or names()
    failed = 0
    for name in targets:
        errors = check(name)
        for e in errors:
            print(f"error: {e}", file=sys.stderr)
        failed += bool(errors)
    print(f"{len(targets) - failed} of {len(targets)} arms valid")
    return 1 if failed else 0


TEMPLATE = """name = "{name}"
extends = "{parent}"
status = "proposed"
owner = "{owner}"
hypothesis = "TODO: one sentence: what this arm changes and what it should improve"

# List only what differs from {parent}; `just arm show {name}` prints the full recipe and the diff.
# Examples (uncomment and edit):
#
# [data]
# corpus = "s0-rules-qa-pilot-2026-11b-t2"   # a corpus under $C
#
# [view]
# kind = "play-cgt"                          # a prompt kind in model/prompt.py
#
# [train.hp]
# lr = 1e-4
"""

README_TEMPLATE = """# {name}

**Hypothesis.** (the same sentence as in arm.toml)

**What changes against {parent}.** `just arm show {name}` prints the diff; say here why.

**How to read the result.** Which scorecard axes should move, and which must not get worse.

**Result.** Not run yet.
"""


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True)


def scaffold(name, parent, arms_dir=ARMS, owner=None):
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", name) or name == "main":
        raise ArmError(f"{name!r}: arm names are lower-case letters, digits and dashes, and not `main`")
    folder = arms_dir / name
    if folder.exists():
        raise ArmError(f"{folder} already exists")
    load(parent, arms_dir)
    if owner is None:
        owner = git("config", "user.name").stdout.strip() or "unknown"
    folder.mkdir(parents=True)
    (folder / "arm.toml").write_text(TEMPLATE.format(name=name, parent=parent, owner=owner.replace('"', "")))
    (folder / "README.md").write_text(README_TEMPLATE.format(name=name, parent=parent))
    return folder


def cmd_new(args):
    branch = git("branch", "--show-current").stdout.strip()
    folder = scaffold(args.name, args.parent)
    print(f"created {folder.relative_to(ROOT)}/ (arm.toml, README.md), extending {args.parent}")
    if branch in ("main", "master") and not args.no_branch:
        result = git("switch", "-c", f"arm/{args.name}")
        print(
            f"switched to a new branch arm/{args.name}"
            if result.returncode == 0
            else f"stayed on {branch}: {result.stderr.strip()}"
        )
    print(
        f"next: write the hypothesis and the changes, then `just arm check {args.name}` and `just arm show {args.name}`"
    )
    return 0


QUEUE_COMMANDS = ("submit", "requests", "run", "report")


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if argv and argv[0] in QUEUE_COMMANDS:  # experiment requests: scripts/arm_queue.py
        import arm_queue

        return arm_queue.main(argv)
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="command", required=True)
    sub.add_parser("list").set_defaults(func=cmd_list)
    s = sub.add_parser("show")
    s.add_argument("name")
    s.set_defaults(func=cmd_show)
    c = sub.add_parser("check")
    c.add_argument("names", nargs="*")
    c.set_defaults(func=cmd_check)
    n = sub.add_parser("new")
    n.add_argument("name")
    n.add_argument("--from", dest="parent", default="main")
    n.add_argument("--no-branch", action="store_true", help="do not create the arm/NAME branch")
    n.set_defaults(func=cmd_new)
    args = p.parse_args(argv)
    try:
        return args.func(args)
    except ArmError as e:
        print(f"error: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
