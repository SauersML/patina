#!/bin/bash
# Which songs this run hears, two at a time.
mkdir -p out
export OMP_NUM_THREADS=2
free -m
printf '%s\n' 0 2 | xargs -P 2 -I{} sh -c 'timeout 3000 python -u lab/echo/run.py engine/bounce out {} > out/m{}.log 2>&1; echo "song {}: $?"; cat out/m{}.log'
