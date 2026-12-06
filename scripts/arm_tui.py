"""A terminal browser for arms/: the arm list on the left, one arm's summary, diff, recipe or commands on the right.

    python3 scripts/arm_tui.py        # or: just arms

Keys: up/down or j/k choose an arm; left/right, tab or 1-4 switch the view; PgUp/PgDn or space scroll;
r reloads from disk (after you edit an arm.toml); q quits. Read-only: it runs nothing.
Needs curses (Linux, macOS, WSL); elsewhere it prints `arm.py list`.
"""

import sys
import textwrap
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import arm  # noqa: E402

VIEWS = ("summary", "diff", "recipe", "commands")
STATUS_COLOUR = {"main": 2, "done": 3, "promoted": 2, "running": 4, "queued": 4, "proposed": 5, "rejected": 1}


def lines_for(name, view, width):
    """The right-hand pane of one arm, as plain lines wrapped to width."""
    try:
        raw = arm.load(name)
        spec = arm.resolve(name)
    except arm.ArmError as e:
        return [f"error: {e}"]
    errors = arm.check(name)
    out = []
    wrap = lambda text, indent="": (
        textwrap.wrap(str(text), width, initial_indent=indent, subsequent_indent=indent) or [indent]
    )  # noqa: E731

    if view == "summary":
        out += [f"{name}   {raw.get('status', '?')}   {' -> '.join(arm.chain(name))}", ""]
        out += wrap(raw.get("hypothesis", ""))
        out.append("")
        for key in ("owner", "run", "compare"):
            out.append(f"{key:8} {spec.get(key, '')}")
        out.append(f"{'suite':8} {spec.get('eval', {}).get('suite', '')}")
        out.append(f"{'view':8} {spec.get('view', {}).get('kind', '')}")
        out.append(f"{'corpus':8} {spec.get('data', {}).get('corpus', '')}")
        steps = [s.get("name", "?") for s in spec.get("train", {}).get("steps", [])]
        out.append(f"{'steps':8} {', '.join(steps)}")
        results = raw.get("results", {})
        out += ["", "results:" if results else "results: not run yet"]
        for key, value in results.items():
            out += wrap(f"{key}: {value}", "  ")
        files = arm.code_files(name)
        if files:
            out += ["", f"arm code: {', '.join(files)} (reviewed by the owner before it runs)"]
    elif view == "diff":
        if name == "main":
            out.append("main is the root: it is the full recipe every other arm changes.")
        else:
            out += [f"changes against {raw.get('extends')}:", ""]
            changes = arm.diff(name)
            for key, before, after in changes:
                out += wrap(f"{key}:", "")
                out += wrap(f"- {arm.short(before, 10_000)}", "    ")
                out += wrap(f"+ {arm.short(after, 10_000)}", "    ")
            if not changes:
                out.append("(no recipe changes; only its own name, run and results)")
    elif view == "recipe":
        for key, value in arm.flatten({k: v for k, v in spec.items() if k not in arm.OWN}).items():
            if key.startswith("eval.suites"):
                continue
            out += wrap(f"{key} = {arm.short(value, 10_000)}", "")
    elif view == "commands":
        if errors:
            out.append("fix the errors first (summary view)")
        else:
            out += ["nothing here runs them; a GPU step needs the owner's go", ""]
            for stage, step, line, note in arm.commands(name):
                out.append(f"# {stage}: {step}" + (f"  ({note})" if note else ""))
                out += wrap(line, "  ")
                out.append("")
    if errors:
        out += ["", "errors:"]
        for e in errors:
            out += wrap(e, "  ")
    return [
        piece
        for line in out
        for piece in (wrap(line, " " * (len(line) - len(line.lstrip()))) if len(line) > width else [line])
    ]


def run(stdscr):
    import curses

    curses.curs_set(0)
    curses.use_default_colors()
    for pair, colour in enumerate(
        (curses.COLOR_RED, curses.COLOR_GREEN, curses.COLOR_CYAN, curses.COLOR_YELLOW, curses.COLOR_MAGENTA), 1
    ):
        curses.init_pair(pair, colour, -1)
    names = arm.names()
    selected, view, scroll = names.index("main") if "main" in names else 0, 0, 0
    cache = {}

    while True:
        stdscr.erase()
        height, width = stdscr.getmaxyx()
        left = min(max(len(n) for n in names) + 12, width // 3)
        right = width - left - 3
        if height < 8 or right < 20:
            stdscr.addstr(0, 0, "window too small"[: width - 1])
            stdscr.refresh()
            if stdscr.getch() in (ord("q"), 27):
                return
            continue

        stdscr.addstr(0, 0, " KnightLM arms "[: width - 1], curses.A_REVERSE)
        tabs = "  ".join(f"{i}:{v}" if i - 1 != view else f"[{i}:{v}]" for i, v in enumerate(VIEWS, 1))
        stdscr.addstr(0, left + 2, tabs[:right])
        for row, name in enumerate(names[: height - 3]):
            statuses = cache.setdefault("_status", {})
            if name not in statuses:
                statuses[name] = arm.load(name).get("status", "?")
            status = statuses[name]
            attr = curses.A_REVERSE if row == selected else 0
            stdscr.addstr(row + 2, 1, f"{name:<{left - 11}}"[: left - 10], attr)
            stdscr.addstr(row + 2, left - 9, f"{status:<9}"[:9], curses.color_pair(STATUS_COLOUR.get(status, 0)))
        for row in range(1, height - 1):
            stdscr.addch(row, left, curses.ACS_VLINE)

        key = (names[selected], VIEWS[view], right)
        if key not in cache:
            cache[key] = lines_for(*key)
        body = cache[key]
        scroll = max(0, min(scroll, len(body) - (height - 3)))
        for row, line in enumerate(body[scroll : scroll + height - 3]):
            attr = curses.A_BOLD if line.startswith(("#", "changes", "results", "errors")) else 0
            if line.startswith("    - "):
                attr = curses.color_pair(1)
            elif line.startswith("    + "):
                attr = curses.color_pair(2)
            stdscr.addstr(row + 2, left + 2, line[:right], attr)
        help_line = "j/k arm  h/l or 1-4 view  space/PgDn scroll  r reload  q quit"
        stdscr.addstr(height - 1, 0, help_line[: width - 1], curses.A_DIM)
        stdscr.refresh()

        ch = stdscr.getch()
        if ch in (ord("q"), 27):
            return
        if ch in (curses.KEY_DOWN, ord("j")) and selected < len(names) - 1:
            selected, scroll = selected + 1, 0
        elif ch in (curses.KEY_UP, ord("k")) and selected > 0:
            selected, scroll = selected - 1, 0
        elif ch in (curses.KEY_RIGHT, ord("l"), ord("\t")):
            view, scroll = (view + 1) % len(VIEWS), 0
        elif ch in (curses.KEY_LEFT, ord("h"), curses.KEY_BTAB):
            view, scroll = (view - 1) % len(VIEWS), 0
        elif ord("1") <= ch <= ord(str(len(VIEWS))):
            view, scroll = ch - ord("1"), 0
        elif ch in (curses.KEY_NPAGE, ord(" ")):
            scroll += height - 4
        elif ch == curses.KEY_PPAGE:
            scroll -= height - 4
        elif ch == ord("r"):
            cache.clear()
            names = arm.names()
            selected = min(selected, len(names) - 1)


def main():
    try:
        import curses
    except ImportError:
        print("curses is not available here (Windows without WSL); showing the list instead.\n")
        return arm.cmd_list(None)
    if not sys.stdout.isatty():
        return arm.cmd_list(None)
    curses.wrapper(run)
    return 0


if __name__ == "__main__":
    sys.exit(main())
