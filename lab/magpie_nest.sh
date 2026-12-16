# The macros on the sound push: does it build, are the tests green, and does each new test notice its fault.
# (host_params' tests are run with the plug-in's features as well: `plug` below)
set -u
mkdir -p out; bad=0
git rev-parse HEAD~1
show() { grep -E "^error|^test result|FAILED|panicked at" -A6 "$1" | cut -c1-400 | head -${2:-60}; }
cargo test --features editor --no-fail-fast > out/tests.txt 2>&1 || bad=1
show out/tests.txt 160
grep -E "^warning" -A3 out/tests.txt | grep -B1 -A2 -E "macros|logic|shelf" | head -20
grep -qE "^error(\[|: could not compile)" out/tests.txt && exit 1
plug="--no-default-features --features plugin,editor --lib"
cargo test $plug --no-fail-fast > out/plugin.txt 2>&1 || bad=1
show out/plugin.txt 40
echo "warnings about the macros without the app: $(grep -A3 -E "^warning" out/plugin.txt | grep -c "src/macros")"
fault() { # NAME FILE TEST OLD NEW [cargo's options]
  cp "$2" /tmp/kept.rs
  python3 - "$2" "$4" "$5" <<'P' || exit 9
import sys
p, old, new = sys.argv[1:]; s = open(p).read(); assert s.count(old) == 1, (s.count(old), old)
open(p, "w").write(s.replace(old, new))
P
  cargo test ${6:---lib} "$3" > out/fault-$1.txt 2>&1; code=$?
  ran=$(grep -oE "[0-9]+ passed; [0-9]+ failed" out/fault-$1.txt | head -1)
  if grep -qE "[1-9][0-9]* failed" out/fault-$1.txt; then echo "FAULT $1: red, as it should be ($ran)"; else echo "FAULT $1: NOT NOTICED (exit $code, $ran)"; bad=1; fi
  grep -E "^error|panicked at" -A2 out/fault-$1.txt | cut -c1-300 | head -4
  cp /tmp/kept.rs "$2"; touch "$2"
}
fault jumps src/host_params.rs a_macro_comes_in_without_a_click "if is_macro || !glides(param) {" "if is_macro || !glides(param) || param != Param::Cutoff {" "$plug"
fault wheel src/host_params.rs a_macro_comes_in_without_a_click "        vm.macros_come_in();
" "" "$plug"
fault shelf src/shelf.rs shelf:: "wiring.text(&wiring.starts())" "wiring.macros().count()"
fault lane src/song.rs synth "param.macro_slot().is_none() && param.apply_to_params(" "param.apply_to_params("
fault room src/logic.rs a_recording_leaves_its_macros_room_behind "!is_send(p) && !(*channel == 0 && is_over_all(p))" "*channel < u16::MAX || is_send(p)"
fault state src/logic.rs a_macro_comes_along "own && p.is_voice() && in_a_patch(p)" "own && in_a_patch(p)"
fault all src/song.rs a_macro_for_all_plays_the_tracks_without_a_patch "    share_panel_macros(&mut events, &mut macros, &bare)?;
" ""
fault swell src/midi_write.rs a_macro_fades_a_track_in "if !fades && fader.next()" "if fader.next()"
fault pitch src/logic.rs a_macros_pitch_is_there_once "!(twice && p == Param::PitchShift)" "(!twice || p == Param::PitchShift)"
fault midwheel src/voice_manager.rs the_song_and_the_player_each_have_their_wheel "            self.macros[at].turn_wheel(value, silent);
            self.turn_gang(at);
        }
    }

    fn own_wheels" "            let _ = silent;
        }
    }

    fn own_wheels"
exit $bad
