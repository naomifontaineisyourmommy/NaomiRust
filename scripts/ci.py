"""GitHub's checks and builds of a pushed commit (`.github/workflows/ci.yml`).

    python scripts/ci.py check [commit]  waits for clippy alone (the quickest), prints its errors
    python scripts/ci.py wait [commit]   waits for every job, prints the errors of failed ones
    python scripts/ci.py exe [commit]    waits for the client alone and puts it in target/release
    python scripts/ci.py pdb [commit]    the same for its symbols (names in a crash.log)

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
import urllib.error
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILES = {
    "exe": ("client", ("naomirust-desktop.exe", "tdr.exe")),
    "pdb": ("symbols", ("naomirust_desktop.pdb",)),
}
# GitHub's storage gives one connection little (0.13 MB/s of 4 here): many take parts.
CONNECTIONS, PART = 32, 1 << 19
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


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def download(run, name, to):
    """The one file inside an artifact's zip."""
    found = json.loads(out("gh", "api", f"repos/{{owner}}/{{repo}}/actions/runs/{run}/artifacts"))
    artifact = next((a for a in found["artifacts"] if a["name"] == name), None)
    if not artifact:
        sys.exit(f"the run has no artifact {name}")
    ask = urllib.request.Request(artifact["archive_download_url"], headers={
        "Authorization": f"Bearer {out('gh', 'auth', 'token').strip()}"})
    try:
        urllib.request.build_opener(NoRedirect).open(ask, timeout=30)
        sys.exit("no address of the artifact")
    except urllib.error.HTTPError as answer:
        if answer.code != 302:
            raise
        url = answer.headers["Location"]  # Signed: needs no token, never print it.

    def part(start):
        end = min(start + PART, size) - 1
        for attempt in range(5):
            try:
                ask = urllib.request.Request(url, headers={"Range": f"bytes={start}-{end}"})
                with urllib.request.urlopen(ask, timeout=30) as answer:
                    data = answer.read()
                if answer.status == 206 and len(data) == end - start + 1:
                    return data
            except OSError:
                time.sleep(attempt + 1)
        raise RuntimeError("the download breaks off")

    begin = time.time()
    with urllib.request.urlopen(urllib.request.Request(url, headers={"Range": "bytes=0-0"}), timeout=30) as head:
        size = int(head.headers["Content-Range"].rsplit("/", 1)[1])
    packed = pathlib.Path(to) / "artifact.zip"
    with ThreadPoolExecutor(CONNECTIONS) as pool, open(packed, "wb") as file:
        for data in pool.map(part, range(0, size, PART)):
            file.write(data)
    print(f"downloaded {size >> 20} MB in {time.time() - begin:.0f} s", flush=True)
    with zipfile.ZipFile(packed) as archive:
        archive.extract(f"{name}.bin", to)


def fetch(run, what):
    key, target = artifact_key(), ROOT / "target/release"
    artifact, files = FILES[what]
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as temp:
        download(run, artifact, temp)
        packed = pathlib.Path(temp) / "files.tar.xz"
        subprocess.run(
            [openssl(), "enc", "-d", "-aes-256-cbc", "-pbkdf2", "-iter", "200000", "-pass",
             "env:TDR_ARTIFACT_KEY", "-in", str(pathlib.Path(temp) / f"{artifact}.bin"), "-out", str(packed)],
            check=True, env={**os.environ, "TDR_ARTIFACT_KEY": key},
        )
        with tarfile.open(packed) as tar:
            tar.extractall(temp, members=[tar.getmember(name) for name in files], filter="data")
        for name in files:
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
    print(target / files[0])


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if len(sys.argv) not in (2, 3) or sys.argv[1] not in ("check", "wait", *FILES):
        sys.exit(__doc__)
    commit = out("git", "rev-parse", sys.argv[2] if len(sys.argv) == 3 else "HEAD").strip()
    only = {"check": "check", "wait": None}.get(sys.argv[1], "client")
    run, jobs = wait(commit, lambda name: only in (None, name))
    bad = [job for job in jobs if job["conclusion"] != "success"]
    for job in bad:
        show_errors(run, job)
    if bad:
        sys.exit(1)
    if only == "client":
        fetch(run, sys.argv[1])


if __name__ == "__main__":
    main()
