"""Takes icons and animations of tdesktop into `assets`, with their lines in upstream.lock.toml.

    python scripts/icons.py menu/reply info/info_back profile/mute.svg
    python scripts/icons.py --animations noresults

An icon is named as in Telegram/Resources/icons: a PNG without its extension (the three
scales are taken), an SVG with it. The release is the one of the lock file.
"""

import concurrent.futures
import hashlib
import pathlib
import re
import sys
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
LOCK = ROOT / "upstream" / "upstream.lock.toml"


def download(url):
    try:
        return urllib.request.urlopen(url, timeout=30).read()
    except OSError as error:
        return error


def add_entry(lock, entry, path):
    """Puts the entry after the last smaller path: two branches rarely meet there."""
    at = len(lock)
    best = ""
    for block in re.finditer(r'\[\[vendored\]\]\npath = "([^"]+)"\n(?:[^\[\n][^\n]*\n?)*', lock):
        if best < block[1] < path:
            best = block[1]
            at = block.end()
    before, after = lock[:at].rstrip("\n"), lock[at:].strip("\n")
    return "\n\n".join(part for part in (before, entry, after) if part) + "\n"


def main():
    names = sys.argv[1:]
    animations = names[:1] == ["--animations"]
    if animations:
        kind, folder = "animations", "assets/tdesktop-animations"
        names = [f"{name}.tgs" for name in names[1:]]
    else:
        kind, folder = "icons", "assets/tdesktop-icons"
        scales = ("", "@2x", "@3x")
        names = [
            full
            for name in names
            for full in ([name] if name.endswith(".svg") else [f"{name}{s}.png" for s in scales])
        ]
    if not names:
        sys.exit(__doc__)
    lock = LOCK.read_text(encoding="utf-8")
    tag = re.search(r'^tag = "([^"]+)"', lock, re.M)[1]
    base = f"https://raw.githubusercontent.com/telegramdesktop/tdesktop/{tag}/Telegram/Resources"
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        files = list(pool.map(lambda name: download(f"{base}/{kind}/{name}"), names))
    failed = False
    for name, data in zip(names, files):
        path = f"{folder}/{name.replace('/', '__')}"
        if not isinstance(data, bytes):
            print("failed:", name, data)
            failed = True
        elif f'path = "{path}"' in lock:
            print("have:", path)
        else:
            (ROOT / path).write_bytes(data)
            digest = hashlib.sha256(data).hexdigest()
            entry = f'[[vendored]]\npath = "{path}"\nupstream = "Telegram/Resources/{kind}/{name}"\nsha256 = "{digest}"'
            lock = add_entry(lock, entry, path)
            print("added:", path)
    LOCK.write_text(lock, encoding="utf-8", newline="\n")
    sys.exit(failed)


if __name__ == "__main__":
    main()
