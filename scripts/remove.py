#!/usr/bin/env python3
"""Take old Patina plug-in bundles away, so that new ones can go in their place.

    python3 -I scripts/remove.py BUNDLE...

The shell scripts here delete nothing themselves; they ask this. Each path is
one bundle, spelled out: Patina or Patina Test, as .clap, .vst3 or .component,
with nothing in it but what a bundle has. If one of them is anything else, all
of them stay. One that isn't there is fine. Of a link only the link goes.
"""
import os
import shutil
import sys

BUNDLES = {name + kind for name in ("Patina", "Patina Test") for kind in (".clap", ".vst3", ".component")}


def refusal(path):
    """Why `path` has to stay, or None."""
    name = os.path.basename(path)
    if name not in BUNDLES:
        return "that isn't the name of a Patina bundle"
    if os.path.islink(path) or not os.path.exists(path):
        return None
    if os.path.isdir(path):
        # (.DS_Store: somebody looked into it with the Finder)
        others = sorted(set(os.listdir(path)) - {"Contents", ".DS_Store"})
        return f"there is more in it than a bundle has: {', '.join(others)}" if others else None
    # On Linux a CLAP is one file
    if os.path.isfile(path) and name.endswith(".clap"):
        return None
    return "that isn't a bundle"


def main(paths):
    if not paths:
        print(__doc__, file=sys.stderr)
        return 2
    refused = [(path, why) for path in paths if (why := refusal(path))]
    for path, why in refused:
        print(f"remove.py: {path}: {why}", file=sys.stderr)
    if refused:
        print("remove.py: nothing was removed", file=sys.stderr)
        return 2
    for path in paths:
        if os.path.islink(path) or os.path.isfile(path):
            os.remove(path)
        elif os.path.isdir(path):
            shutil.rmtree(path)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
