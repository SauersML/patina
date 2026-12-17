#!/bin/bash
# try_linux.sh LAB: lab only. The first try's own few lines, on Linux: opened without a word it takes the song beside it, or
# its copy in the home folder where nothing can be written beside it; never writes over that copy; keeps no settings.
LAB=$1; O=$PWD/pictures/try; name="Patina first try"; mkdir -p $O
export DISPLAY=:98 WGPU_BACKEND=vulkan HOME=$RUNNER_TEMP/home
mkdir -p $HOME
Xvfb :98 -screen 0 1420x960x24 > /dev/null 2>&1 &
sleep 2
openbox > /dev/null 2>&1 &
box="$HOME/$name"; app="$box/$name.app/Contents"; song="The Long Way Home.song"
mkdir -p "$app/MacOS" "$app/Resources"
cp target/fast/patina "$app/MacOS/$name"
cp songs/the-long-way-home.song "$app/Resources/$song"
cp songs/the-long-way-home.song "$box/$song"
own="$HOME/Library/Application Support/$name/$song"
wrong=0
check() { if [ "$2" = yes ]; then echo "yes  $1"; else echo "NO   $1"; wrong=1; fi; }
is() { "$@" > /dev/null 2>&1 && echo yes || echo no; }
open() { # NAME: open it, press Space, take a picture, close it
  "$app/MacOS/$name" > $O/$1.txt 2>&1 &
  local a=$! w
  for i in $(seq 40); do w=$(xdotool search --onlyvisible --name "first try" | tail -1); [ -n "$w" ] && break; sleep 0.5; done
  check "$1: a window with its own name" $(is test -n "$w")
  xdotool windowactivate --sync $w; sleep 2
  xdotool key space; sleep 2
  import -window root $O/$1.png
  check "$1: it is still there" $(is kill -0 $a)
  kill $a; wait $a 2>/dev/null
}
open beside
check "beside: no copy was made" $(is test ! -e "$own")
mv "$box/$song" "$box/moved.song"
open copy
check "copy: it is the song" $(is cmp "$own" songs/the-long-way-home.song)
echo "# by hand" >> "$own"
open again
check "again: what was written by hand is still there" $(is grep -q "# by hand" "$own")
echo "in the home folder:"; (cd $HOME && find . -type f | sort)
exit $wrong
