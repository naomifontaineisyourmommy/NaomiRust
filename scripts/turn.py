"""Runs a command when its turn comes: one at a time on this computer, over all worktrees.

    python scripts/turn.py build cargo check -p tdr-app
    python scripts/turn.py demo powershell -File scripts/demo.ps1 ...

`build` is for everything cargo compiles, `demo` for what needs the mouse and the front
window. The system drops the lock when the process ends, however it ends. Waiting may take
longer than a foreground command is allowed: run it in the background.
"""

import os
import pathlib
import subprocess
import sys
import time

KINDS = ("build", "demo")


def try_lock(file):
    try:
        if os.name == "nt":
            import msvcrt

            file.seek(0)
            msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return True
    except OSError:
        return False


def main():
    if len(sys.argv) < 3 or sys.argv[1] not in KINDS:
        sys.exit(__doc__)
    kind, command = sys.argv[1], sys.argv[2:]
    here = pathlib.Path(__file__).resolve().parent
    git = subprocess.run(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
        cwd=here, capture_output=True, text=True, check=True,
    ).stdout.strip()
    lock = open(pathlib.Path(git) / f"turn-{kind}.lock", "a+")
    holder = pathlib.Path(git) / f"turn-{kind}.txt"
    start = time.time()
    told = False
    while not try_lock(lock):
        if not told:
            who = holder.read_text(encoding="utf-8") if holder.exists() else "?"
            print(f"waiting for the {kind} turn of: {who}", flush=True)
            told = True
        time.sleep(1)
    holder.write_text(f"{os.getcwd()}: {' '.join(command)[:200]}", encoding="utf-8")
    if told:
        print(f"waited {time.time() - start:.0f} s", flush=True)
    sys.exit(subprocess.run(command).returncode)


if __name__ == "__main__":
    main()
