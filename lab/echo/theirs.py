"""The same songs heard by Basic Pitch (Spotify, Apache 2.0): python theirs.py OUT N [stem.wav track]"""
import json
import sys
from pathlib import Path

import score


def main(out, n):
    from basic_pitch import ICASSP_2022_MODEL_PATH
    from basic_pitch.inference import predict
    out = Path(out)
    true = [tuple(x) for x in json.loads((out / f"m{n}.true.json").read_text())]
    pitched = score.once([t for t in true if t[0] != "beat"])
    result = {}
    for name, wav in [("whole", out / f"m{n}.wav")] + [(d.stem, d) for d in sorted((out / "apart").glob(f"**/m{n}/*.wav"))]:
        if name == "drums":
            continue
        _, _, notes = predict(str(wav), ICASSP_2022_MODEL_PATH)
        found = [("?", int(p), float(a), float(b), float(v)) for a, b, p, v, *_ in notes]
        result[name] = found
    said = {"mix": score.f1(pitched, score.once(result["whole"]))}
    said["mix"]["with_ends"] = score.f1(pitched, score.once(result["whole"]), True)["f1"]
    if "bass" in result:
        bass = [t for t in true if t[0] == "bass"]
        said["bass, taken apart"] = score.f1(bass, result["bass"])
        rest = [x for k, v in result.items() if k not in ("whole",) for x in v]
        said["taken apart, together"] = score.f1(pitched, score.once(rest))
        said["taken apart, together"]["with_ends"] = score.f1(pitched, score.once(rest), True)["f1"]
    (out / f"m{n}.theirs.json").write_text(json.dumps(said, indent=1))
    print(json.dumps(said, indent=1))


if __name__ == "__main__":
    main(sys.argv[1], int(sys.argv[2]))
