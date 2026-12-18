#!/bin/bash
# A power cut, some seconds after a song was saved. Needs root and the device mapper.
#   power-cut.sh PROGRAM FILESYSTEM SECONDS
# At that moment the disk is held, and what it has been given until then is copied. The copy
# is what a computer finds that is switched on again.
set -eu
program=$1; kind=$2; seconds=$3; name=cut-$$
work=$(mktemp -d)
truncate -s 400M "$work/disk"
"mkfs.$kind" -q "$work/disk"
loop=$(losetup -f --show "$work/disk")
size=$(blockdev --getsz "$loop")
dmsetup create $name --table "0 $size linear $loop 0"
mkdir "$work/on" "$work/after"
mount "/dev/mapper/$name" "$work/on"
printf 'bpm 120\ntrack bass\nC4:1 D4\n' > "$work/on/x.song"
for i in $(seq 200); do echo "# line $i of a song that took somebody a week" >> "$work/on/x.song"; done
before=$(stat -c %s "$work/on/x.song")
sync
sleep 1
HOME=$work "$program" "$work/on/x.song" > "$work/said" &
pid=$!
until grep -q written "$work/said"; do sleep 0.05; done
sleep "$seconds"
# (nolockfs: the file system is not told, or it would write everything now)
dmsetup suspend --nolockfs $name
cp --sparse=always "$work/disk" "$work/found"
dmsetup resume $name
kill -9 $pid; wait $pid 2> /dev/null || true
umount "$work/on"
dmsetup remove $name
losetup -d "$loop"
loop=$(losetup -f --show "$work/found")
[ "$kind" = btrfs ] && btrfs device scan --forget > /dev/null
mount "$loop" "$work/after"
after=$(stat -c %s "$work/after/x.song" 2> /dev/null || echo gone)
has=$(grep -c . "$work/after/x.song" 2> /dev/null || true)
note=$(grep -o 'C4:1 .4' "$work/after/x.song" 2> /dev/null || echo none)
beside=$(ls -A "$work/after" | grep -c '^\.x\.song' || true)
echo "$kind, cut after $seconds s: $before bytes before, $after after, $has lines, note: $note, files beside it: $beside"
umount "$work/after"
losetup -d "$loop"
