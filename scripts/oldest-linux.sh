#!/usr/bin/env bash
# oldest-linux.sh FILE...: fails if a finished Linux file wants a newer C library
# than docs/install.md promises. It would not load on anything older, and the machine
# that built it never notices.
set -euo pipefail
promised=2.39 # Ubuntu 24.04

for file; do
    wants=$(objdump -T "$file" | grep -oE 'GLIBC_[0-9.]+' | sort -uV | tail -1)
    wants=${wants#GLIBC_}
    echo "$file wants glibc $wants"
    if [[ $(printf '%s\n' "$wants" "$promised" | sort -V | tail -1) != "$promised" ]]; then
        echo "::error::$file needs glibc $wants, so it does not load where glibc is $promised. Which of its functions:"
        objdump -T "$file" | grep -F "GLIBC_$wants"
        exit 1
    fi
done
