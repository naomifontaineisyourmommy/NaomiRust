"""GitHub's checks and builds of a pushed commit (`.github/workflows/ci.yml`).

    python scripts/ci.py wait [commit]   waits for every job, prints the errors of failed ones
    python scripts/ci.py exe [commit]    waits for the client alone and puts it in target/release

The commit is HEAD by default and must be pushed. Takes minutes: run it in the background.
Needs the GitHub CLI (`gh auth login`) and, for the client, `TDR_ARTIFACT_KEY` in the `.env`
of the main checkout: the artifact is encrypted, it carries the API credentials.
"""

import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILES = ("naomirust-desktop.exe", "naomirust_desktop.pdb", "tdr.exe")
LIMIT = 90 * 60


def out(*command, check=True):
    done = subprocess.run(command, cwd=ROOT, capture_output=True, encoding="utf-8", errors="replace")
    if check and done.returncode:
        raise RuntimeError(f"{' '.join(command[:4])}: {done.stderr.strip()}")
    return done.stdout


def find_run(commit):
    found = json.loads(out("gh", "run", "list", "--workflow", "ci.yml", "--commit", commit,
                           "--event", "push", "--limit", "1", "--json", "databaseId"))
    return str(found[0]["databaseId"]) if found else None


def jobs_of(run):
    return json.loads(out("gh", "run", "view", run, "--json", "jobs"))["jobs"]


def wait(commit, wanted):
    """The run and its jobs once those `wanted` are over."""
    start, run, told = time.time(), None, set()
    while time.time() - start < LIMIT:
        try:
            run = run or find_run(commit)
            jobs = [j for j in jobs_of(run) if wanted(j["name"])] if run else []
        except RuntimeError as error:  # The network comes and goes.
            print(error, flush=True)
            jobs = []
        for job in jobs:
            if job["status"] == "completed" and job["name"] not in told:
                told.add(job["name"])
                print(f"{job['name']}: {job['conclusion']}", flush=True)
        if jobs and all(j["status"] == "completed" for j in jobs):
            return run, jobs
        if not run and time.time() - start > 180:
            sys.exit(f"no run for {commit[:9]}: is it pushed, to main or claude/**?")
        time.sleep(15)
    sys.exit("waited too long")


def show_errors(run, job):
    log = out("gh", "run", "view", run, "--job", str(job["databaseId"]), "--log-failed", check=False)
    lines = [re.sub(r"\x1b\[[0-9;]*m", "", line.split("\t")[-1]) for line in log.splitlines()]
    lines = [re.sub(r"^\S*\d{4}-\d\d-\d\dT\S+ ", "", line) for line in lines]
    bad = re.compile(r"^(error|warning: unused)|panicked at|FAILED|^Diff in|##\[error\]")
    keep = sorted({k for i, line in enumerate(lines) if bad.search(line) for k in range(i, i + 7)})
    print(f"--- {job['name']}")
    print("\n".join(lines[k] for k in keep[:150] if k < len(lines)) or "\n".join(lines[-40:]))


def artifact_key():
    git = out("git", "rev-parse", "--path-format=absolute", "--git-common-dir").strip()
    for line in (pathlib.Path(git).parent / ".env").read_text(encoding="utf-8").splitlines():
        name, _, value = line.partition("=")
        if name.strip() == "TDR_ARTIFACT_KEY":
            return value.strip().strip('"')
    sys.exit("no TDR_ARTIFACT_KEY in .env of the main checkout")


def openssl():
    beside_git = pathlib.Path(shutil.which("git") or "").parent.parent
    places = [shutil.which("openssl"), *(beside_git / p / "openssl.exe" for p in ("mingw64/bin", "usr/bin", "bin"))]
    return next((str(p) for p in places if p and pathlib.Path(p).exists()), None) or sys.exit("no openssl")


def fetch(run):
    key, target = artifact_key(), ROOT / "target/release"
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as temp:
        out("gh", "run", "download", run, "--name", "client", "--dir", temp)
        packed = pathlib.Path(temp) / "client.tgz"
        subprocess.run(
            [openssl(), "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000", "-pass",
             "env:TDR_ARTIFACT_KEY", "-in", str(pathlib.Path(temp) / "client.bin"), "-out", str(packed)],
            check=True, env={**os.environ, "TDR_ARTIFACT_KEY": key},
        )
        with tarfile.open(packed) as tar:
            tar.extractall(temp, members=[tar.getmember(name) for name in FILES], filter="data")
        for name in FILES:
            # A new file, not new contents: cargo's own copy is a link to the same one. The
            # client may be running: then its file is only moved away.
            to, old = target / name, target / f"{name}.old"
            if to.exists():
                old.unlink(missing_ok=True)
                to.rename(old)
            (pathlib.Path(temp) / name).rename(to)
            try:
                old.unlink(missing_ok=True)
            except PermissionError:
                print(f"{name} is running: the new one is used from its next start")
    print(target / FILES[0])


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if len(sys.argv) not in (2, 3) or sys.argv[1] not in ("wait", "exe"):
        sys.exit(__doc__)
    commit = out("git", "rev-parse", sys.argv[2] if len(sys.argv) == 3 else "HEAD").strip()
    only_client = sys.argv[1] == "exe"
    run, jobs = wait(commit, lambda name: name == "client" or not only_client)
    bad = [job for job in jobs if job["conclusion"] != "success"]
    for job in bad:
        show_errors(run, job)
    if bad:
        sys.exit(1)
    if only_client:
        fetch(run)


if __name__ == "__main__":
    main()
