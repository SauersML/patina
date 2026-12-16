"""scale.py PERCENT: how large Windows draws on the main display, set as its own settings do it (two types nobody documents).
Ends with 1 if this display can't do that."""
import ctypes
import struct
import sys
import time

USER = ctypes.windll.user32
STEPS = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500]


def display():
    paths, modes = ctypes.c_uint32(), ctypes.c_uint32()
    said = USER.GetDisplayConfigBufferSizes(2, ctypes.byref(paths), ctypes.byref(modes))
    if said or not paths.value:
        sys.exit("no active display to ask (%s, %d)" % (said, paths.value))
    p, m = ctypes.create_string_buffer(72 * paths.value), ctypes.create_string_buffer(64 * modes.value)
    said = USER.QueryDisplayConfig(2, ctypes.byref(paths), p, ctypes.byref(modes), m, None)
    if said:
        sys.exit("the display could not be asked (%s)" % said)
    return struct.unpack_from("<8sI", p.raw)


def look(card, source):
    ask = ctypes.create_string_buffer(struct.pack("<iI8sIiii", -3, 32, card, source, 0, 0, 0), 32)
    said = USER.DisplayConfigGetDeviceInfo(ask)
    if said:
        sys.exit("its scaling could not be read (%s)" % said)
    return struct.unpack_from("<iii", ask.raw, 20)


card, source = display()
least, now, most = look(card, source)
offer = [STEPS[i - least] for i in range(least, most + 1)]
print("scaling is %d %%, this display offers %s" % (STEPS[now - least], offer))
want = int(sys.argv[1])
if want not in offer:
    sys.exit("NOT POSSIBLE here: %d %%" % want)
order = ctypes.create_string_buffer(struct.pack("<iI8sIi", -4, 24, card, source, STEPS.index(want) + least), 24)
said = USER.DisplayConfigSetDeviceInfo(order)
time.sleep(3)
least, now, _ = look(card, source)
print("asked for %d %% (%s), is %d %%" % (want, said, STEPS[now - least]))
sys.exit(0 if STEPS[now - least] == want else 1)
