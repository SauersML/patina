#!/usr/bin/env python3
"""The licences of everything built into a download, from Cargo.lock.

    python3 -I scripts/thank_you_notes.py app|plugin|au FOLDER [TARGET...]

Writes FOLDER/packages.txt (every package, its licence and the text of it) and
FOLDER/rust-library.html (the same for Rust's own library, as Rust ships it).
Without a TARGET it is the machine this runs on. Stops when a package comes
under terms that are not in READ below: read them, then add them or drop the
package.
"""

import json
import pathlib
import re
import shutil
import subprocess
import sys

# Terms that ask for no more than what this script does: keep the text with the program
READ = set(
    "MIT MIT-0 Apache-2.0 Zlib ISC 0BSD BSD-2-Clause BSD-3-Clause BSL-1.0 Unicode-3.0 "
    "Unicode-DFS-2016 OFL-1.1 Ubuntu-font-1.0 Unlicense CC0-1.0".split()
)
TEXT = re.compile(r"(?i)(licen[cs]e|copying|copyright|notice|unlicense|ofl|ufl)")
CODE = {".rs", ".toml", ".json", ".yml", ".yaml", ".py", ".sh"}
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated \
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the \
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit \
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the \
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE \
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR \
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR \
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def say(*command):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout.decode()


def built_in(feature, target):
    """Every package that ends up in the program: what Patina needs, what that needs, and so on, but not what only
    builds or tests it."""
    meta = json.loads(say("cargo", "metadata", "--format-version=1", "--locked", "--no-default-features",
                          "--features", feature, "--filter-platform", target))
    needs = {n["id"]: [d["pkg"] for d in n["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
             for n in meta["resolve"]["nodes"]}
    todo, seen = [meta["resolve"]["root"]], set()
    while todo:
        package = todo.pop()
        if package not in seen:
            seen.add(package)
            todo += needs[package]
    seen.remove(meta["resolve"]["root"])
    return {p["id"]: p for p in meta["packages"] if p["id"] in seen}


def ways(terms):
    """`terms`, an SPDX expression, as the sets of licences that each satisfy it."""
    tokens = re.findall(r"[()]|[^\s()]+", terms.replace("/", " OR "))

    def one():
        token = tokens.pop(0)
        if token == "(":
            found = either()
            tokens.pop(0)
            return found
        if tokens[:1] == ["WITH"]:  # an exception only ever allows more
            del tokens[:2]
        return [{token}]

    def both():
        found = one()
        while tokens[:1] == ["AND"]:
            tokens.pop(0)
            other = one()
            found = [a | b for a in found for b in other]
        return found

    def either():
        found = both()
        while tokens[:1] == ["OR"]:
            tokens.pop(0)
            found = found + both()
        return found

    return either()


def texts(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in folder.rglob("*") if f.is_file() and TEXT.match(f.name) and f.suffix not in CODE]
    if package["license_file"]:
        files.append(folder / package["license_file"])
    return [f.read_text(encoding="utf-8", errors="replace").strip() for f in sorted(set(files))]


def main(feature, folder, *targets):
    if not targets:
        targets = re.findall(r"^host: (\S+)", say("rustc", "-vV"), re.M)
    packages = {}
    for target in targets:
        packages |= built_in(feature, target)
    packages = sorted(packages.values(), key=lambda p: (p["name"], p["version"]))

    found, bare, unread = {}, [], []  # a text, without its line breaks: (as written, whose)
    for p in packages:
        name, terms = f"{p['name']} {p['version']}", p["license"] or "terms of its own"
        fine = [way for way in ways(terms) if way <= READ] if p["license"] else []
        if not fine:
            unread.append(f"{name}: {terms}")
        own = texts(p)
        if not own:
            bare.append((name, p, fine))
        for text in own:
            found.setdefault(" ".join(text.split()).lower(), (text, []))[1].append(name)

    # Some packages only name their licence. Its text is always the same, but for who wrote the package
    apache = next((text for key, (text, _) in found.items() if key.startswith("apache license version 2.0")), None)
    for name, p, fine in bare:
        if any(way <= {"Unlicense", "CC0-1.0"} for way in fine):
            continue  # given away: nothing to keep
        if any(way == {"MIT"} for way in fine):
            authors = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in p["authors"]) or f"the authors of {p['name']}"
            text = f"Copyright (c) {authors}\n\n{MIT}"
        elif apache and any(way == {"Apache-2.0"} for way in fine):
            text = apache
        elif fine:
            unread.append(f"{name}: {p['license']}, and its text is missing")
            continue
        else:
            continue
        found.setdefault(" ".join(text.split()).lower(), (text, []))[1].append(name)
    if unread or not packages:
        sys.exit("thank_you_notes.py: nobody has read these terms yet:\n  " + "\n  ".join(unread or ["no packages"]))

    out = ["Patina is built with these packages. Thank you to everybody who wrote them.",
           "Rust's own library has a page of its own: rust-library.html.", ""]
    out += [f"{p['name']} {p['version']}: {p['license']}" + (f", {p['repository']}" if p["repository"] else "")
            for p in packages]
    for text, whose in found.values():
        out += ["", "=" * 80, ", ".join(dict.fromkeys(whose)), "=" * 80, "", text]
    folder = pathlib.Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "packages.txt").write_bytes(("\n".join(out) + "\n").replace("\r\n", "\n").encode())
    rust = pathlib.Path(say("rustc", "--print", "sysroot").strip()) / "share/doc/rust/COPYRIGHT-library.html"
    shutil.copyfile(rust, folder / "rust-library.html")
    print(f"{folder}: {len(packages)} packages, {len(found)} texts; {len(bare)} packages only name their licence")


if __name__ == "__main__":
    if len(sys.argv) < 3 or sys.argv[1] not in ("app", "plugin", "au"):
        sys.exit(__doc__)
    main(*sys.argv[1:])
