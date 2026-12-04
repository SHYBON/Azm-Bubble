"""Build the voice-clone reference from a folder of raw samples.

Reads whatever the owner recorded (wav / ogg / flac / mp3), trims silence, then
keeps only the clips that measure as the same speaker. That matters: a denoised
clip can sit far from his own voice inside the cloning model's embedding space,
and mixing it in makes the clone generic instead of his.

The output is a folder of short chunks plus a manifest, because the model averages
one embedding per file - one long stitched wav would blur the seams.

    python tools/voice-ref.py --src SAMPLES --out D:/AzmVoice/reference \
        --seconds 26 --model D:/AzmVoice/model
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import wave
from pathlib import Path

import numpy as np
import soundfile as sf

RATE = 22050  # the rate XTTS reads a reference at
EXTS = {".wav", ".ogg", ".flac", ".mp3", ".m4a", ".aiff", ".aif"}
FRAME = 0.02  # 20 ms analysis frames
MIN_SPAN = 2.0
MAX_SPAN = 12.0


def load_mono(path):
    audio, rate = sf.read(str(path), dtype="float32", always_2d=True)
    mono = audio.mean(axis=1)
    if rate != RATE:
        import librosa

        mono = librosa.resample(mono, orig_sr=rate, target_sr=RATE).astype("float32")
    return np.ascontiguousarray(mono, dtype="float32")


def frame_db(audio):
    n = max(1, int(FRAME * RATE))
    usable = (len(audio) // n) * n
    if usable == 0:
        return np.zeros(0, dtype="float32")
    rms = np.sqrt(np.mean(audio[:usable].reshape(-1, n) ** 2, axis=1) + 1e-12)
    return 20.0 * np.log10(rms + 1e-9)


def speech_spans(audio):
    """Contiguous runs of frames above the noise floor of that clip."""
    db = frame_db(audio)
    if db.size == 0:
        return []
    floor = float(np.percentile(db, 15))
    threshold = max(floor + 8.0, float(np.percentile(db, 55)))
    voiced = db >= threshold
    runs = []
    start = None
    for i, on in enumerate(voiced):
        if on and start is None:
            start = i
        elif not on and start is not None:
            runs.append([start, i])
            start = None
    if start is not None:
        runs.append([start, len(voiced)])
    # Bridge pauses shorter than 0.35 s so a sentence stays one span.
    merged = []
    for a, b in runs:
        if merged and (a - merged[-1][1]) * FRAME < 0.35:
            merged[-1][1] = b
        else:
            merged.append([a, b])
    n = int(FRAME * RATE)
    return [(a * n, min(b * n, len(audio))) for a, b in merged if (b - a) * FRAME >= MIN_SPAN]


def snr(audio):
    db = frame_db(audio)
    if db.size == 0:
        return 0.0
    return float(np.percentile(db, 90) - np.percentile(db, 15))


def unit(v):
    v = np.asarray(v, dtype="float32").flatten()
    return v / (float(np.linalg.norm(v)) + 1e-9)


def same_speaker(emb):
    """Drop the clips far from the majority, then measure against what is left.

    The majority decides: a minute of plain phone notes outweighs one denoised
    studio file, and the plain recordings are what still sounds like him.
    """
    live = list(range(len(emb)))
    for _ in range(3):
        if len(live) < 4:
            break
        centroid = unit(emb[live].mean(axis=0))
        sims = emb[live] @ centroid
        cut = float(np.percentile(sims, 25))
        nxt = [i for i, s in zip(live, sims) if s >= cut]
        if len(nxt) == len(live) or len(nxt) < 3:
            break
        live = nxt
    return live


def build(src, out, seconds, model_dir):
    import torch
    from TTS.tts.configs.xtts_config import XttsConfig
    from TTS.tts.models.xtts import Xtts

    cfg = XttsConfig()
    cfg.load_json(str(model_dir / "config.json"))
    model = Xtts(cfg)
    model.load_checkpoint(cfg, checkpoint_dir=str(model_dir), eval=True)
    if torch.cuda.is_available():
        model.cuda()

    def embedding(audio):
        with torch.inference_mode():
            v = model.get_speaker_embedding(torch.from_numpy(audio).unsqueeze(0), RATE)
        return unit(v.cpu().numpy())

    files = sorted(p for p in src.rglob("*") if p.suffix.lower() in EXTS and p.is_file())
    spans = []
    digests = {}
    per_file = {}
    for path in files:
        digest = hashlib.sha1(path.read_bytes()).hexdigest()[:12]
        if digest in digests:  # the same recording saved twice must not count twice
            per_file[path.name] = {"skipped": "duplicate of " + digests[digest]}
            continue
        digests[digest] = path.name
        try:
            audio = load_mono(path)
        except Exception as err:  # an unreadable clip must not stop the pack
            per_file[path.name] = {"error": type(err).__name__ + ": " + str(err)}
            continue
        kept = 0
        for a, b in speech_spans(audio):
            span = np.ascontiguousarray(audio[a:b], dtype="float32")
            if len(span) / RATE > MAX_SPAN:
                span = span[: int(MAX_SPAN * RATE)]
            if float(np.max(np.abs(span))) < 0.02:
                continue
            spans.append({"from": path.name, "audio": span, "snr": snr(audio)})
            kept += 1
        per_file[path.name] = {
            "seconds": round(len(audio) / RATE, 2),
            "usableSpans": kept,
            "snrDb": round(snr(audio), 1),
        }

    if not spans:
        raise SystemExit("no usable speech found in " + str(src))

    emb = np.stack([embedding(s["audio"]) for s in spans])
    live = same_speaker(emb)
    centroid = unit(emb[live].mean(axis=0))
    ranked = sorted(live, key=lambda i: -float(emb[i] @ centroid))

    out.mkdir(parents=True, exist_ok=True)
    for stale in out.glob("chunk-*.wav"):
        stale.unlink()
    picked = []
    total = 0.0
    for i in ranked:
        name = "chunk-%02d.wav" % len(picked)
        with wave.open(str(out / name), "wb") as handle:
            handle.setnchannels(1)
            handle.setsampwidth(2)
            handle.setframerate(RATE)
            handle.writeframes((np.clip(spans[i]["audio"], -1.0, 1.0) * 32767).astype("<i2").tobytes())
        picked.append(
            {
                "file": name,
                "from": spans[i]["from"],
                "seconds": round(len(spans[i]["audio"]) / RATE, 2),
                "sameSpeakerScore": round(float(emb[i] @ centroid), 3),
            }
        )
        total += len(spans[i]["audio"]) / RATE
        if total >= seconds:
            break

    report = {
        "reference": str(out),
        "model": str(model_dir),
        "sampleRate": RATE,
        "chunks": picked,
        "seconds": round(total, 2),
        "spansFound": len(spans),
        "spansDroppedAsOtherSpeaker": len(spans) - len(live),
        "sources": per_file,
    }
    (out / "manifest.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8"
    )
    return report


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--seconds", type=float, default=26.0)
    ap.add_argument("--model", default=os.environ.get("AZM_MODEL", "D:/AzmVoice/model"))
    args = ap.parse_args()
    report = build(Path(args.src), Path(args.out), args.seconds, Path(args.model))
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
