"""Two recordings: a stereo tone of 8 s at 44.1 kHz, a sung-like take of 6 s at 48 kHz."""
import math
import os
import struct
import wave
os.makedirs("renders", exist_ok=True)
def write(name, rate, channels, frames):
    with wave.open(name, "wb") as w:
        w.setnchannels(channels), w.setsampwidth(2), w.setframerate(rate)
        w.writeframes(b"".join(struct.pack("<" + "h" * channels, *(int(max(-1, min(1, x)) * 32767) for x in f)) for f in frames))
def tone(rate=44100, f=130.8128):
    for n in range(8 * rate):
        p = 2 * math.pi * f * n / rate
        s = [math.sin(k * p + k * k * 0.3) / k for k in range(1, 9)]
        yield 0.3 * sum(s), 0.3 * sum(x * (-1) ** i for i, x in enumerate(s))
def take(rate=48000):
    p = 0.0
    for n in range(6 * rate):
        t = n / rate
        note = [57, 60, 59, 57][min(3, int(t / 1.5))] + 0.3 * math.sin(2 * math.pi * 5.5 * t)
        f = 440 * 2 ** ((note - 69) / 12)
        p += 2 * math.pi * f / rate
        lit = min(1, (t % 1.5) / 0.03, (1.5 - t % 1.5) / 0.05)
        yield (0.25 * lit * sum(math.sin(k * p) / k * (1 + 3 * math.exp(-((k * f - 700) / 250) ** 2) + 2 * math.exp(-((k * f - 1200) / 300) ** 2)) for k in range(1, 16)),)
write("renders/tone.wav", 44100, 2, tone())
write("renders/take.wav", 48000, 1, take())
