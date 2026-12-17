"""Wolf Fifth, the 30 seconds around the moment. Writes the .song files beside it.

Every chord note is a bundle of strings, each `rate` beats per beat further out than its neighbour: in hertz they
stand apart by the tempo itself. The tempo lane is the tuning peg of the whole piece."""
from math import log2
from pathlib import Path

SYNTHS = '''
synth wolf                      # up to nine strings side by side, in step when the note begins
  rate = 1 0..32                # how often neighbours meet, a beat
  strings = 2 1..9              # two: a soft wow. nine: a hit
  dark = 1200hz 60hz..14khz
  pull = 0 0..0.7               # they pull each other: they stay in step longer, then slip round at once
  even = tau*s*rate
  turn = even + 2*sum(8, (i % 2 == 1 ? -1 : 1)*pull^i/i*sin(i*even))
  out = sum(9, saw(pitch, turn*(i - 5))*clamp((strings + 1)/2 - abs(i - 5), 0, 1))/sqrt(strings) | lowpass(dark, 0.25)
  attack = 3ms
  release = 60ms

synth floor                     # the bass: three strings that cancel where the kick is
  rate = 1 0..8
  hole = 1 0..1
  edge = 500hz 60hz..8khz
  turn = tau*s*rate
  low = sine(pitch) - hole*0.5*(sine(pitch, turn) + sine(pitch, -turn))
  top = saw(pitch) - hole*0.5*(saw(pitch, turn) + saw(pitch, -turn)) | lowpass(edge, 0.3)
  out = low + 0.6*top | drive(1.6)
  attack = 4ms
  release = 60ms

synth voice                     # the only one that is always in tune
  lift = 0 -2..2                # half steps, for the one note that is pulled into tune
  tone = pitch*2^(lift/12)*(1 + 0.006*sine(5.3hz)*smoothstep(300ms, 900ms, t))
  reed = square(tone, 0.3) + 0.6*saw(tone)
  open = 1 0.3..4
  out = reed | lowpass(open*(1100hz + 2600hz*exp(-t/400ms)), 0.2)
  attack = 8ms
  release = 180ms
  glide = 35ms
  voices = 1

synth thud                      # the kick, tuned; higher up it is the tom
  fall = 1 + 4.5*exp(-t/8ms) + 1.2*exp(-t/40ms)
  out = sine(pitch*fall)*exp(-t/170ms) + 0.12*hiss()*exp(-t/1.5ms) | drive(2.2)
  release = 80ms

synth crack                     # the snare
  body = sine(185hz*(1 + 0.9*exp(-t/10ms)))*exp(-t/60ms)
  wires = hiss(side)*exp(-t/95ms) | bandpass(2300hz, 0.8)
  air = hiss(side)*exp(-t/70ms) | highpass(4500hz)
  out = body + 1.3*wires + 0.8*air + 0.4*hiss()*exp(-t/5ms) | drive(2)
  release = 60ms

synth cricket                   # the hat: nine high tones that meet four times a beat
  rate = 4 0..16
  turn = tau*s*rate
  tick(hz) = sum(9, sine(hz, turn*(i - 5)))
  out = tick(5230hz) + tick(7470hz) + tick(9890hz)
'''

A, T, S, U, B, END = 0, 16, 22, 25, 28, 48     # groove, tuning, standing still, the slip, the big part
LIFT = 12*log2((3/2)/(45/32))                   # from the scale's C# to a pure fifth over G
ROOTS = [('G2', 4), ('F2', 4), ('Eb2', 4), ('D2', 2), ('F2', 2)]
LOW = [('G1', 4), ('F1', 4), ('Eb1', 4), ('D1', 2), ('F1', 2)]
TUNE = [('G4', 1.5), ('D5', 2.5), ('C5', 1), ('Bb4', 1), ('A4', 2), ('G4', 1.5), ('Eb5', 2.5), ('D5', 1), ('A4', 1), ('C5', 2)]
NAMES = 'C C# D Eb E F F# G Ab A Bb B'.split()
# name, half steps over the root, beats a beat (as the notes: 2 to 3 to 4 to 6 to 8), gain
BUNDLES = [('w2', 0, 1.0, 0.5), ('w3', 7, 1.5, 0.42), ('w4', 12, 2.0, 0.36), ('w6', 19, 3.0, 0.26), ('w8', 24, 4.0, 0.2)]


def up(note, by):
    k = NAMES.index(note[:-1]) + 12 * int(note[-1]) + by
    return NAMES[k % 12] + str(k // 12)


def song(name, big_rate, big_strings, big_pull=0):
    P = {}
    put = lambda track, beat, note, length, vel=0.8: P.setdefault(track, []).append((beat, note, length, vel))

    def line(track, start, notes, by=0, vel=0.8, stop=END):
        for note, length in notes:
            if start < stop:
                put(track, start, up(note, by), length, vel)
            start += length

    for w, by, _, _ in BUNDLES:
        line(w, A, ROOTS, by)
        put(w, T, up('G2', by), S - T)
        put(w, U, up('G2', by), B - U - 0.4)
        line(w, B, ROOTS + [('G2', 4)], by)
        put('still', S, up('G2', by), U - S, 0.8)
    line('bass', A, LOW); put('bass', T, 'G1', S - T); line('bass', B, LOW + [('G1', 4)])
    put('rest', S, 'G1', U - S)
    line('tune', A, TUNE); put('tune', T, 'G4', 1.5); put('tune', T + 1.5, 'C#5', S + 2 - T - 1.5); put('tune', S + 2, 'Bb4', 1, 0.55)
    line('tune', B, TUNE + [('G4', 1.5), ('D5', 2.5)], 0, 0.95); line('under', B, TUNE + [('G4', 1.5), ('D5', 2.5)], -12, 0.8)
    third = 1 / 3
    for bar in range(4):                         # the kick has the root's beats, the toms have the fifth's
        b = A + 4 * bar
        put('kick', b, 'G1', 0.5, 1); put('kick', b + 2.5, 'G1', 0.5, 0.7); put('snare', b + 2, 'D4', 0.5, 0.8)
        for at, n in ((2 * third, 'D2'), (4 * third, 'D2')) + (((10 * third, 'G2'), (11 * third, 'D2')) if bar % 2 else ()):
            put('tom', b + at, n, 0.3, 0.6)
        put('hat', b, 'C5', 4, 0.5)
    put('kick', T, 'G1', 0.5, 1)                 # then nothing but strings, bass and tune until it stands still
    for bar in range(5):
        b = B + 4 * bar
        for at, v in ((0, 1), (0.75, 0.8), (2.5, 0.95)): put('kick', b + at, 'G1', 0.5, v)
        for at, v in ((1, 1), (3, 1), (1.75, 0.3), (3.5, 0.35)): put('snare', b + at, 'D4', 0.4, v)
        for at, n in ((2 * third, 'D2'), (4 * third, 'G2')) + (((10 * third, 'G2'), (11 * third, 'D2')) if bar % 2 else ()): put('tom', b + at, n, 0.3, 0.7)
        put('hat', b, 'C5', 4, 0.7)

    out = [f'# {name}: an out-of-tune fifth howls, its howling is the beat, and in tune the beat stands still', 'bpm 144', 'gate 0.98', 'tail 3', 'set reverb_wet=0', 'tuning pure just root=G3', SYNTHS]
    head = {'still': 'synth=wolf rate=0 strings=2 dark=1.6khz tuning=pure gain=0.36 reverb_send=0.3', 'bass': 'synth=floor gain=0.9', 'rest': 'synth=floor rate=0 hole=0 edge=300hz gain=0.6',
            'tune': 'synth=voice tuning=pure gain=0.42 reverb_send=0.22', 'under': 'synth=voice tuning=pure gain=0.25', 'kick': 'synth=thud gain=1.3', 'tom': 'synth=thud gain=0.5 pan=-0.2 reverb_send=0.1',
            'snare': 'synth=crack gain=0.8 reverb_send=0.08', 'hat': 'synth=cricket gain=0.16 pan=0.15'}
    for w, _, rate, gain in BUNDLES:
        head[w] = f'synth=wolf rate={rate} tuning=pure gain={gain} pan={0 if w == "w2" else 0.35 if w in ("w3", "w8") else -0.35} duck=0.5 duck_from=kick duck_release=0.12'
    for t, h in head.items():
        out.append(f'\ntrack {t} {h}')
        out += [f'>{b:.4f} {n}:{l:.4f}@{v:.2f}' for b, n, l, v in sorted(P[t])]
    out += ['\nautomate bpm', f'144 >{T} 20:{S - T}@exp >{S} 48 >{U} 20 144:{B - U}@exp']
    for w, _, rate, _ in BUNDLES:
        out += [f'automate {w}.rate', f'{rate} >{U} {4 * rate} >{B} {big_rate * rate}', f'automate {w}.strings', f'2.5 >{T} 2 >{U} 2 9:{B - U} >{B} {big_strings}',
                f'automate {w}.pull', f'0 >{T} 0.6:{S - T} >{U} 0.6 0:{B - U} >{B} {big_pull}', f'automate {w}.dark', f'1400 >{T} 3000:{S - T} >{U} 700 12000:{B - U}@exp >{B} 8500']
    out += ['bus wolves tracks=' + ','.join(b[0] for b in BUNDLES), 'automate wolves.gain', f'1 >{T} 1 1.1:{S - T} >{U} 0.4 2.6:{B - U}@exp >{B} 1.35', 'automate wolves.dist', f'0 >{B} 0.4',
            'automate bass.gain', f'0.55 >{T} 0.6 >{B} 1.05', 'automate kick.gain', f'0.8 >{B} 1.35', 'automate snare.gain', f'0.6 >{B} 1.15', 'automate hat.gain', f'0.45 >{B} 0.7',
            'automate tune.gain', f'0.34 >{T} 0.42 >{B} 0.78', 'automate tune.open', f'1.6 >{B} 3.4', 'automate under.open', '2.6']
    out += ['automate bass.edge', f'400 >{B} 2600', 'automate hat.rate', f'2 >{B} 4', 'automate tune.lift', f'0 >{S - 1} {LIFT:.4f}:1@smooth >{S + 2} 0', 'automate limit', f'-4 >{B} -7']
    text = '\n'.join(out) + '\n'
    (Path(__file__).resolve().parent / f'{name}.song').write_text(text)
    print(name, sum(len(v) for v in P.values()), 'notes')


song('wolf-nine', 1, 9)
song('wolf-double', 2, 5)
song('wolf-lurch', 1, 9, 0.45)
