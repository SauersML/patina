"""Four voices leave one note for a chord, each on its own path, and Patina
says its name over them. Every message is a bundle with a time tag."""
import socket, struct, time

udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
start = time.time() + 0.3

def osc(at, address, *args):
    text = lambda s: s.encode() + b"\0" * (4 - len(s.encode()) % 4)
    tags = "," + "".join("s" if isinstance(a, str) else "f" for a in args)
    data = b"".join(text(a) if isinstance(a, str) else struct.pack(">f", a) for a in args)
    message = text(address) + text(tags) + data
    ntp = start + at + 2208988800
    tag = struct.pack(">II", int(ntp), int((ntp % 1) * 2**32))
    udp.sendto(b"#bundle\0" + tag + struct.pack(">I", len(message)) + message, ("127.0.0.1", 9000))

osc(0, "/patina/param", "attack", 0.4, "release", 1.5, "reverb_wet", 0.3, "vox_dry", 0.7)
chords = [[45, 45, 45, 45], [45, 52, 61, 71], [38, 54, 57, 64], [45, 52, 57, 61]]
places = [-0.2, 0.7, -0.7, 0.3]
for v in range(4):
    osc(0, "/patina/on", v, chords[0][v], 0.7, "cutoff", 300, "gain", 0.6)
ease = lambda x: x * x * (3 - 2 * x)
steps = 100
for c in range(3):
    for k in range(1, steps + 1):
        x, at = k / steps, 1 + 3 * c + 2 * k / steps
        time.sleep(max(0, start + at - 0.25 - time.time()))
        for v in range(4):
            y = ease(min(1, max(0, x * 1.6 - 0.2 * v)))
            note = chords[c][v] + (chords[c + 1][v] - chords[c][v]) * y
            cutoff = [300 + 2200 * y, 2500 - 1300 * y, 1200 - 700 * y][c]
            pan = places[v] * (y if c == 0 else 1)
            osc(at, "/patina/set", v, "note", note, "cutoff", cutoff, "pan", pan)
for at, note in [(5.0, 57), (8.0, 54), (11.0, 57)]:
    osc(at, "/patina/say", "P-AH-T-IY1-N-AH.", note, 0.9, 0.9)
for v in range(4):
    osc(11.5 + 0.4 * v, "/patina/off", v)
