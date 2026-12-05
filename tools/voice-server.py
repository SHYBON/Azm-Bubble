#!/usr/bin/env python3
"""عزم's private voice-clone server.

Serves the owner's cloned voice on 127.0.0.1 only. The model weights and the
reference recording live outside the git repository, and nothing here is sent
anywhere: the bubble asks for text, this answers with WAV bytes.

With `pip install faster-whisper` in the same environment the server also becomes
the microphone's transcriber: POST /listen takes the clip and answers its text, and
/health reports `stt: true` so the bubble keeps speech on this machine instead of
sending it to a provider.

    python tools/voice-server.py --model D:/AzmVoice/model \
        --reference D:/AzmVoice/reference \
        --ffmpeg D:/AzmVoice/ffmpeg/ffmpeg-master-latest-win64-gpl-shared/bin --port 8765
"""

from __future__ import annotations

import argparse
import io
import json
import os
import re
import sys
import threading
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

MAX_CHARS = 900
# A pushed-to-talk take is a few seconds of opus; anything past this is a bug, not
# a sentence, and the bubble already refuses it before uploading.
MAX_AUDIO = 12_000_000
SAMPLE_RATE = 24000

# XTTS speaks faster or slower on its own length knob — no resampling pass.
PERSONA_SPEED = {"rabeen": 1.0, "nashit": 1.14, "naeis": 0.88}
# Measured on this machine: temperature 0.75 gave the same sentence in 3.9 s and
# 8.7 s; 0.6 holds a 0.77 min/max spread and still sounds like him.
TEMPERATURE = 0.6
TOP_P = 0.8
SECONDS_PER_CHAR = 0.095
MIN_SECONDS = 0.75
ACCEPT_ERROR = 0.35
MAX_TAKES = 3
# The bubble waits 120s (voice_clone.rs GENERATE) before it falls back to نايف, so
# a long reply must not spend that budget on retakes it cannot finish anyway.
# Measured here: ~80 ms per character, so 600 chars is ~48s of first takes.
BUDGET_S = 75.0
REF_RATE = 22050  # the rate the XTTS GPT codes audio at, before the vocoder resamples
CODE_STRIDE = 1024  # samples per GPT token

_MODEL = None
_MODEL_DIR = ""
_REF: Path | None = None
_REFS: list = []
_DEVICE = "cpu"
_REF_SECONDS = 0.0
_SAMPLE_RATE = SAMPLE_RATE
_VOICE: dict[str, object] = {}
# One GPU, one model: two replies at once would corrupt each other's latents.
_GEN = threading.Lock()

SENTENCE = re.compile(r"(?<=[.!؟?])\s+")
# The Arabic comma is followed by a space by convention, but not always — cutting
# there anyway keeps a run-on reply in breath-sized pieces. Latin "," and "." need
# the space, or "1,000" and "3.5" would be sliced apart and read as two numbers.
COMMA = re.compile(r"(?:(?<=،)\s*|(?<=[,.])\s+)")
CLAUSE_CHARS = 70  # a longer stretch is cut at its commas before speaking
CLAUSE_MIN = 18  # so a fragment never has to carry the whole clone on its own
MAX_PIECE = 240  # beyond this the model starts swallowing words


def log(*a: object) -> None:
    print(*a, file=sys.stderr, flush=True)


def wav_bytes(samples, rate: int = SAMPLE_RATE) -> bytes:
    """16-bit mono PCM in a RIFF wav, which is what the bubble plays."""
    import numpy as np

    peak = float(np.max(np.abs(samples))) if len(samples) else 0.0
    if peak > 1e-6:
        samples = samples / peak * 0.89
    pcm = (np.clip(samples, -1.0, 1.0) * 32767.0).astype("<i2")
    buf = io.BytesIO()
    with wave.open(buf, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(rate)
        out.writeframes(pcm.tobytes())
    return buf.getvalue()


def duration(path: Path) -> float:
    import soundfile as sf

    info = sf.info(str(path))
    return float(info.frames) / float(info.samplerate or SAMPLE_RATE)


def cut_clause(part: str) -> list[str]:
    """Slice an over-long clause at its own commas, keeping the text verbatim.

    A cut is only taken where both sides can stand alone, which is what keeps a
    short leading interjection («أبشر،») from blocking every comma after it: the
    fragment simply rides along with the next one instead of being spoken apart.
    """
    if len(part) <= CLAUSE_CHARS:
        return [part]
    pieces: list[str] = []
    start = 0
    for hit in COMMA.finditer(part):
        end = hit.end()
        if end - start >= CLAUSE_MIN and len(part) - end >= CLAUSE_MIN:
            pieces.append(part[start:end].strip())
            start = end
    pieces.append(part[start:].strip())
    return [p for p in pieces if p]


def hard_slice(piece: str) -> list[str]:
    """Last-resort cut for a comma-free run, always between words.

    A comma-free stretch with no space in reach (a long token, an unspaced run) is
    better spoken one word over the limit than sliced through the middle of a word,
    so the next space is taken if it is close.
    """
    out: list[str] = []
    while len(piece) > MAX_PIECE:
        cut = piece.rfind(" ", 0, MAX_PIECE)
        if cut < MAX_PIECE // 2:
            near = piece.find(" ", MAX_PIECE)
            cut = near if 0 <= near <= int(MAX_PIECE * 1.5) else MAX_PIECE
        out.append(piece[:cut].strip())
        piece = piece[cut:].strip()
    if piece:
        out.append(piece)
    return out


def split(text: str) -> list[str]:
    """Breath-sized chunks — XTTS drifts when handed a whole paragraph at once.

    Clauses joined only by commas are still a single breath for the model, so an
    over-long sentence is cut at its commas first and only sliced at a space if a
    piece is still too long. Nothing is added or dropped: the pieces rejoin to the
    original words.
    """
    out: list[str] = []
    for part in (p.strip() for p in SENTENCE.split(text) if p.strip()):
        for piece in cut_clause(part):
            out.extend(hard_slice(piece))
    return out or [text]


def ref_paths(ref: Path) -> list:
    """A folder of chunks is what tools/voice-ref.py produces; a single wav still works."""
    if ref.is_dir():
        found = sorted(ref.glob("chunk-*.wav")) or sorted(ref.glob("*.wav"))
        if not found:
            raise SystemExit(f"no reference wav files inside {ref}")
        return [str(p) for p in found]
    return [str(ref)]


def expected_seconds(chars: int, speed: float) -> float:
    """How long a sentence of this many characters should take to say."""
    return max(chars * SECONDS_PER_CHAR, MIN_SECONDS) / speed


def seed_for(text: str, lang: str, persona: str, take_no: int) -> int:
    import hashlib

    blob = "|".join([text, lang, persona, str(take_no)]).encode("utf-8")
    return int.from_bytes(hashlib.sha256(blob).digest()[:4], "big")


def trim(audio, head: float = 0.10, tail: float = 0.22):
    """Cut the silence the model pads each take with, so replies do not drag."""
    import numpy as np

    if audio.size == 0:
        return audio
    n = max(1, int(0.02 * _SAMPLE_RATE))
    usable = (len(audio) // n) * n
    if usable == 0:
        return audio
    rms = np.sqrt(np.mean(audio[:usable].reshape(-1, n) ** 2, axis=1) + 1e-12)
    loud = rms > 10.0 ** (-45.0 / 20.0)
    if not loud.any():
        return audio
    first = int(np.argmax(loud))
    last = usable - int(np.argmax(loud[::-1]))
    return audio[max(0, first - int(head * _SAMPLE_RATE)) : min(len(audio), last + int(tail * _SAMPLE_RATE))]


def load(model_dir: Path, ref: Path, device: str) -> None:
    global _MODEL, _MODEL_DIR, _DEVICE, _REF_SECONDS, _SAMPLE_RATE, _VOICE, _REFS
    import torch

    os.environ.setdefault("TTS_HOME", str(model_dir.parent))
    os.environ.setdefault("HF_HOME", str(model_dir.parent / "hf"))
    from TTS.tts.configs.xtts_config import XttsConfig
    from TTS.tts.models.xtts import Xtts

    _DEVICE = device if device != "auto" else ("cuda" if torch.cuda.is_available() else "cpu")
    if _DEVICE == "cuda" and not torch.cuda.is_available():
        _DEVICE = "cpu"
    _REFS = ref_paths(ref)
    _REF_SECONDS = sum(duration(Path(p)) for p in _REFS)
    config = XttsConfig()
    config.load_json(str(model_dir / "config.json"))
    model = Xtts(config)
    model.load_checkpoint(config, checkpoint_dir=str(model_dir), eval=True)
    if _DEVICE == "cuda":
        model.cuda()
    _MODEL = model
    _MODEL_DIR = str(model_dir)
    # The vocoder resamples to output_sample_rate; audio.sample_rate (22050) is the
    # *input* rate. Writing the wav at 22050 would play the clone slow and deep.
    _SAMPLE_RATE = int(config.audio.output_sample_rate or config.audio.sample_rate or SAMPLE_RATE)
    # His reference never changes between replies, so its latents are computed once
    # instead of re-reading ~28 s of audio for every sentence chunk.
    cond, emb = model.get_conditioning_latents(
        audio_path=_REFS,
        max_ref_length=int(config.max_ref_len),
        gpt_cond_len=int(config.gpt_cond_len),
        gpt_cond_chunk_len=int(config.gpt_cond_chunk_len),
        sound_norm_refs=True,
    )
    _VOICE = {"gpt_cond_latent": cond, "speaker_embedding": emb}
    # The first pass through the GPT is slow (kernels, caches); paying it here
    # keeps the bubble's first reply at the same speed as every later one, and
    # it is the only honest way to say "ready" on /health.
    with _GEN:
        render("أبشر، هذا صوتي.", "ar", "rabeen")
    log(
        f"model ready · {_DEVICE} · reference {_REF_SECONDS:.1f}s in {len(_REFS)} chunks"
        f" · {_SAMPLE_RATE} Hz"
    )


def take(chunk: str, lang: str, speed: float, seed: int):
    import numpy as np
    import torch

    torch.manual_seed(seed)
    np.random.seed(seed)
    # One GPT token is 1024 samples at the model's 22050 Hz input rate, so the
    # sentence's own length can bound a runaway take before it is generated.
    pre = max(len(chunk) * SECONDS_PER_CHAR, MIN_SECONDS)
    cap = int(2.0 * pre * REF_RATE / CODE_STRIDE) + 32
    out = _MODEL.inference(
        chunk,
        lang,
        _VOICE["gpt_cond_latent"],
        _VOICE["speaker_embedding"],
        temperature=TEMPERATURE,
        top_p=TOP_P,
        speed=speed,
        max_new_tokens=cap,
    )
    return np.asarray(out["wav"], dtype="float32")


def render_one(chunk: str, lang: str, persona: str, index: int, budget: float):
    """One sentence, retaken while its length is implausible for what was asked.

    XTTS samples, so the same sentence can lose a word or run long. Dropping words
    from his own voice is the worst thing the bubble can do, so each take is
    measured against the character count and retried a bounded number of times,
    keeping the closest take if none passes.
    """
    speed = PERSONA_SPEED.get(persona, 1.0)
    want = expected_seconds(len(chunk), speed)
    # Retaking is only worth it if the reply can still be finished inside the budget.
    takes = MAX_TAKES if budget > 4.0 * want else (2 if budget > 2.0 * want else 1)
    if takes < MAX_TAKES:
        log(f"budget spent on “{chunk[:28]}” — {takes} take(s)")
    best = None
    for attempt in range(takes):
        audio = take(chunk, lang, speed, seed_for(chunk, lang, persona, attempt + index))
        seconds = len(audio) / _SAMPLE_RATE
        err = abs(seconds - want) / want
        if best is None or err < best[1]:
            best = (audio, err)
        # A two-word reply is honestly short, so only the relative band is trusted
        # on sentences long enough for the character count to mean something.
        if err <= ACCEPT_ERROR or (want <= 2.0 and abs(seconds - want) <= 1.0):
            return trim(audio), attempt, round(err, 3)
    return trim(best[0]), takes - 1, round(best[1], 3)


def render(text: str, lang: str, persona: str) -> bytes:
    import numpy as np

    started = time.time()
    pieces = []
    retakes = 0
    worst = 0.0
    chunks = split(text[:MAX_CHARS])
    for index, chunk in enumerate(chunks):
        audio, attempts, err = render_one(chunk, lang, persona, index, BUDGET_S - (time.time() - started))
        if pieces:
            pieces.append(np.zeros(int(0.09 * _SAMPLE_RATE), dtype="float32"))  # the pause he would take
        pieces.append(audio)
        retakes += attempts
        worst = max(worst, err)
    audio = np.concatenate(pieces) if pieces else np.zeros(1, dtype="float32")
    gen = time.time() - started
    song = len(audio) / _SAMPLE_RATE
    log(
        json.dumps(
            {
                "chars": len(text),
                "chunks": len(chunks),
                "lang": lang,
                "persona": persona,
                "gen_s": round(gen, 2),
                "audio_s": round(song, 2),
                "rtf": round(gen / song, 2) if song else None,
                "retakes": retakes,
                "lengthError": worst,
                "device": _DEVICE,
            },
            ensure_ascii=False,
        )
    )
    return wav_bytes(audio, _SAMPLE_RATE)


_WHISPER = None
_WHISPER_NAME = ""
_WHISPER_WHY = ""
# XTTS and whisper on one GPU are fine one after the other, not at once.
_STT = threading.Lock()


def whisper_load(name: str, device: str) -> None:
    """Loads the transcriber off the request thread.

    /health is polled by the panel, so a cold whisper may never sit in front of it;
    until this finishes the server honestly answers `stt: false` and the bubble
    routes the microphone to the provider instead.
    """
    global _WHISPER, _WHISPER_WHY

    if not name:
        _WHISPER_WHY = 'التحويل مطفأ (--whisper "")'
        return
    try:
        from faster_whisper import WhisperModel
    except ImportError:
        _WHISPER_WHY = "ما فيه faster-whisper في هذه البيئة — pip install faster-whisper"
        log(_WHISPER_WHY)
        return
    last: Exception | None = None
    for want in ("cuda", "cpu") if device == "cuda" else (device,):
        try:
            _WHISPER = WhisperModel(
                name, device=want, compute_type="float16" if want == "cuda" else "int8"
            )
            log(f"whisper «{name}» جاهز على {want}")
            return
        except Exception as err:
            last = err
    _WHISPER_WHY = f"«{name}» ما انفتح: {last}"
    log(_WHISPER_WHY)


def whisper_transcribe(blob: bytes, lang: str) -> tuple[str, str, int]:
    """Bytes in, text out — with the language that was actually spoken.

    The bubble never claims to know whether he said Arabic or English, so whisper
    detects it and reports the guess back; a mixed reply from the model still gets
    transcribed in the language it was spoken in.
    """
    import time

    if _WHISPER is None:
        raise RuntimeError(_WHISPER_WHY or "المحوّل ما حمّل بعد")
    started = time.time()
    with _STT:
        segments, info = _WHISPER.transcribe(
            io.BytesIO(blob), language=lang or None, beam_size=1, vad_filter=True
        )
        # `segments` is lazy: consuming it outside the lock would let a second take
        # decode while XTTS is still writing to the same GPU.
        text = " ".join(seg.text.strip() for seg in segments if seg.text.strip())
    return text.strip(), (getattr(info, "language", "") or lang), int((time.time() - started) * 1000)


class Handler(BaseHTTPRequestHandler):
    def _send(self, code: int, body: bytes, kind: str) -> None:
        try:
            self.send_response(code)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except OSError:
            # The bubble hangs up when a reply is superseded mid-synthesis. The
            # audio was made and nobody is waiting for it — one line, no traceback.
            log("client left before the reply was delivered")

    def do_GET(self):  # noqa: N802 - http.server API
        if self.path.rstrip("/") not in ("/health", "/"):
            self._send(404, b'{"ok": false}', "application/json")
            return
        body = {
            "ok": _MODEL is not None,
            "model": "XTTS-v2" if _MODEL is not None else "",
            "modelDir": _MODEL_DIR,
            "referenceSeconds": round(_REF_SECONDS, 2),
            "referenceChunks": len(_REFS),
            "device": _DEVICE,
            "stt": _WHISPER is not None,
            "sttModel": _WHISPER_NAME if _WHISPER is not None else "",
            "sttNote": "" if _WHISPER is not None else _WHISPER_WHY,
            "note": "" if _MODEL is not None else "الموديل ما حمّل",
        }
        self._send(200, json.dumps(body, ensure_ascii=False).encode(), "application/json")

    def do_POST(self):  # noqa: N802 - http.server API
        if self.path.rstrip("/") == "/listen":
            self.listen_take()
            return
        if self.path.rstrip("/") != "/say":
            self._send(404, b'{"error":"not-found"}', "application/json")
            return
        if _MODEL is None:
            self._send(503, b'{"error":"model-not-loaded"}', "application/json")
            return
        try:
            length = int(self.headers.get("Content-Length") or 0)
            req = json.loads(self.rfile.read(length) or b"{}")
            text = str(req.get("text") or "").strip()
            if not text:
                raise ValueError("empty text")
            lang = req.get("lang") if req.get("lang") in ("ar", "en") else "ar"
            with _GEN:
                body = render(text, lang, str(req.get("persona") or "rabeen"))
            self._send(200, body, "audio/wav")
        except Exception as err:  # the bubble needs a reason, not a stack trace
            log(f"say failed: {err!r}")
            self._send(400, json.dumps({"error": str(err)}).encode(), "application/json")

    def listen_take(self) -> None:
        """Takes the raw clip the browser recorded and answers with its text."""
        if _WHISPER is None:
            self._send(
                503,
                json.dumps({"error": _WHISPER_WHY or "no transcriber"}, ensure_ascii=False).encode(),
                "application/json",
            )
            return
        try:
            length = int(self.headers.get("Content-Length") or 0)
            if length <= 0:
                raise ValueError("empty audio")
            if length > MAX_AUDIO:
                raise ValueError(f"audio too large: {length} bytes")
            blob = self.rfile.read(length)
            hint = (self.headers.get("X-Azm-Lang") or "").strip()
            text, spoken, ms = whisper_transcribe(blob, hint if hint in ("ar", "en") else "")
            self._send(
                200,
                json.dumps(
                    {"text": text, "language": spoken, "ms": ms, "bytes": length},
                    ensure_ascii=False,
                ).encode(),
                "application/json",
            )
        except Exception as err:
            log(f"listen failed: {err!r}")
            self._send(
                400,
                json.dumps({"error": str(err)}, ensure_ascii=False).encode(),
                "application/json",
            )

    def log_message(self, fmt: str, *a: object) -> None:
        log("http " + (fmt % a))


def already_running(host: str, port: int) -> bool:
    """True when a clone server already owns the port.

    Windows lets a second socket reuse a listening port, so two sidecars can bind
    8765 at once and requests land on either — the log stops meaning anything and
    two copies of XTTS fight over one GPU. The bubble is told to keep one server.
    """
    import socket

    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
        probe.settimeout(0.4)
        return probe.connect_ex((host, port)) == 0


class Server(ThreadingHTTPServer):
    allow_reuse_address = False  # a port clash must raise, not silently share
    daemon_threads = True


def main() -> int:
    global _REF, _WHISPER_NAME

    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True, help="local XTTS-v2 folder with config.json")
    ap.add_argument(
        "--reference",
        required=True,
        help="folder of reference chunks from tools/voice-ref.py, or one wav",
    )
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=8765)
    ap.add_argument("--device", default="auto", choices=["auto", "cuda", "cpu"])
    ap.add_argument(
        "--ffmpeg",
        default=os.environ.get("AZM_FFMPEG", ""),
        help="folder with FFmpeg shared DLLs — torchcodec needs them to read the reference wav",
    )
    ap.add_argument(
        "--whisper",
        default=os.environ.get("AZM_WHISPER", "small"),
        help='faster-whisper size for push-to-talk; "" keeps the microphone off this server',
    )
    args = ap.parse_args()

    if args.ffmpeg and hasattr(os, "add_dll_directory"):
        dlls = Path(args.ffmpeg)
        if dlls.is_dir():
            os.add_dll_directory(str(dlls))
        else:
            log(f"no FFmpeg folder at {dlls} — the model will fail to read the reference wav")

    if args.host not in ("127.0.0.1", "localhost"):
        log("refusing to bind off-loopback: the cloned voice stays on this machine")
        return 2
    model_dir, ref = Path(args.model), Path(args.reference)
    if not (model_dir / "config.json").exists():
        log(f"no model at {model_dir} — download XTTS-v2 there first")
        return 2
    if not ref.exists():
        log(f"no reference wav at {ref} — build it with tools/voice-ref.py")
        return 2
    _REF = ref

    if already_running(args.host, args.port):
        log(f"a clone server already holds {args.host}:{args.port} — leaving it alone")
        return 0

    # Binding before the model loads means a port clash costs no VRAM, and the
    # socket stays held while XTTS warms up so nothing else can slip in.
    try:
        server = Server((args.host, args.port), Handler)
    except OSError as err:
        log(f"cannot listen on {args.host}:{args.port} — {err}")
        return 3

    load(model_dir, ref, args.device)

    _WHISPER_NAME = args.whisper.strip()
    threading.Thread(
        target=whisper_load, args=(_WHISPER_NAME, _DEVICE), name="azm-whisper", daemon=True
    ).start()

    log(f"عزم clone voice · http://{args.host}:{args.port}")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
