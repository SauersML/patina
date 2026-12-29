#!/usr/bin/env python3
"""The licences of everything built into a download, from Cargo.lock.

    python3 -I scripts/thank_you_notes.py app|plugin|plugin,editor|au FOLDER [TARGET...]

Writes FOLDER/packages.txt (every package and the fonts in it, each with its
licence and the text of it), FOLDER/rust-library.html (the same for Rust's
own library, as Rust ships it) and FOLDER/README.txt (which Patina this is, and
where it lives: scripts/start-here.txt). Without a TARGET it is the machine this
runs on.
Stops when a package comes under terms that are not in READ below: read them,
then add them or drop the package.
"""

import json
import pathlib
import re
import shutil
import struct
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
ISC = """Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby \
granted, provided that the above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL \
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, \
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN \
AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR \
PERFORMANCE OF THIS SOFTWARE."""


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


def engraved(font):
    """The copyright and the licence that a font file carries in itself."""
    data, words = font.read_bytes(), {}
    for i in range(struct.unpack_from(">H", data, 4)[0]):
        tag, _, table, _ = struct.unpack_from(">4s3L", data, 12 + 16 * i)
        if tag != b"name":
            continue
        _, count, strings = struct.unpack_from(">3H", data, table)
        for j in range(count):
            platform, _, language, what, size, at = struct.unpack_from(">6H", data, table + 6 + 12 * j)
            if what in (0, 13, 14) and language in (0, 0x409):  # copyright, licence, its address; in English
                at += table + strings
                words[what] = data[at:at + size].decode("mac_roman" if platform == 1 else "utf-16-be", "replace")
    return "\n\n".join(words[k].strip() for k in sorted(words) if words[k].strip())


def texts(name, folder, license_file=None):
    """The licence texts in a package's folder, and those of the fonts in it."""
    files = [f for f in folder.rglob("*") if f.is_file() and f.suffix not in CODE]
    fonts = [f for f in files if f.suffix.lower() in (".ttf", ".otf")
             and not {"tests", "examples", "benches"} & set(f.relative_to(folder).parts)]
    cases = {f.parent for f in fonts}
    own = {f for f in files if TEXT.match(f.name) and f.parent not in cases}
    if license_file:
        own.add(folder / license_file)
    beside = {f for f in files if f.parent in cases and (f.suffix == ".txt" or TEXT.match(f.name))}
    for f in fonts:
        if not engraved(f) and not any(b.parent == f.parent for b in beside):
            sys.exit(f"thank_you_notes.py: {name}: the font {f.name} says nothing of its licence")

    def read(some):
        return [f.read_text(encoding="utf-8", errors="replace").strip() for f in sorted(some)]

    return read(own), read(beside) + [f"The font {f.name}:\n\n{engraved(f)}" for f in sorted(fonts) if engraved(f)]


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
        own, of_fonts = texts(p["name"], pathlib.Path(p["manifest_path"]).parent, p["license_file"])
        if not own:
            bare.append((name, p, [way - {"OFL-1.1", "Ubuntu-font-1.0"} if of_fonts else way for way in fine]))
        for text in own + of_fonts:
            found.setdefault(" ".join(text.split()).lower(), (text, []))[1].append(name)

    # The letters in Patina's own windows are somebody else's work too
    for text in texts("Patina", pathlib.Path(__file__).resolve().parent.parent / "assets/fonts")[1]:
        found.setdefault(" ".join(text.split()).lower(), (text, []))[1].append("Patina's own letters")

    # Some packages only name their licence. Its text is always the same, but for who wrote the package
    apache = next((text for key, (text, _) in found.items() if key.startswith("apache license version 2.0")), None)
    for name, p, fine in bare:
        if any(way <= {"Unlicense", "CC0-1.0", "BSL-1.0"} for way in fine):
            continue  # given away, or (BSL) only the source has to keep the text: a compiled program needn't
        short = next((words for terms, words in (("MIT", MIT), ("ISC", ISC)) if {terms} in fine), None)
        if short:
            authors = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in p["authors"]) or f"the authors of {p['name']}"
            text = f"Copyright (c) {authors}\n\n{short}"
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
    # Whoever is given only the download finds where Patina comes from, and the songs, sounds and manual
    root = pathlib.Path(__file__).resolve().parent.parent
    version = re.search(r'^version = "(.*)"', (root / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    about = (root / "scripts/start-here.txt").read_text(encoding="utf-8").replace("{version}", version)
    about += "\npackages.txt and rust-library.html, beside this file, are the licenses of everything built into Patina.\n"
    (folder / "README.txt").write_bytes(about.replace("\r\n", "\n").encode())
    print(f"{folder}: {len(packages)} packages, {len(found)} texts; {len(bare)} packages only name their licence")


if __name__ == "__main__":
    if len(sys.argv) < 3 or sys.argv[1] not in ("app", "plugin", "plugin,editor", "au"):
        sys.exit(__doc__)
    main(*sys.argv[1:])
