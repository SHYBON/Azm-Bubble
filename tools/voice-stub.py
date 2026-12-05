#!/usr/bin/env python3
"""Contract stub for the voice-clone chain — not a model, and it says so.

Answers the three routes the bubble talks to (/health, /say and /listen) with a
short *silent* 24 kHz wav or a fixed line of text, so tests can prove the client,
the transport and playback end to end without a GPU and without making any noise.

    python tools/voice-stub.py --port 8799
"""

from __future__ import annotations

import argparse
import io
import json
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

RATE = 24000
SECONDS = 0.6
ECHO = "أبشر، هذا نص من العقد"


def silent_wav(seconds: float = SECONDS) -> bytes:
    buf = io.BytesIO()
    with wave.open(buf, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes(b"\x00\x00" * int(RATE * seconds))
    return buf.getvalue()


class Handler(BaseHTTPRequestHandler):
    def send(self, code: int, body: bytes, kind: str) -> None:
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):  # noqa: N802 - http.server API
        if self.path.rstrip("/") != "/health":
            self.send(404, b'{"ok": false}', "application/json")
            return
        self.send(
            200,
            json.dumps(
                {
                    "ok": True,
                    "model": "stub-silent",
                    "device": "none",
                    "referenceSeconds": 0.0,
                    "stt": True,
                    "sttModel": "stub-echo",
                    "sttNote": "contract stub — answers a fixed line",
                    "note": "contract stub — no model here",
                }
            ).encode(),
            "application/json",
        )

    def do_POST(self):  # noqa: N802 - http.server API
        if self.path.rstrip("/") == "/listen":
            self.listen()
            return
        if self.path.rstrip("/") != "/say":
            self.send(404, b'{"error":"not-found"}', "application/json")
            return
        length = int(self.headers.get("Content-Length") or 0)
        req = json.loads(self.rfile.read(length) or b"{}")
        if not str(req.get("text") or "").strip():
            self.send(400, b'{"error":"empty-text"}', "application/json")
            return
        self.send(200, silent_wav(), "audio/wav")

    def listen(self) -> None:
        """Proves the sidecar path really is taken before the provider one."""
        started = time.time()
        length = int(self.headers.get("Content-Length") or 0)
        if length <= 0:
            self.send(400, b'{"error":"empty-audio"}', "application/json")
            return
        blob = self.rfile.read(length)
        self.send(
            200,
            json.dumps(
                {
                    "text": ECHO,
                    "language": (self.headers.get("X-Azm-Lang") or "ar").strip() or "ar",
                    "ms": int((time.time() - started) * 1000),
                    "bytes": length,
                },
                ensure_ascii=False,
            ).encode(),
            "application/json",
        )

    def log_message(self, fmt: str, *a: object) -> None:
        pass


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--host", default="127.0.0.1")
    ap.add_argument("--port", type=int, default=8799)
    args = ap.parse_args()
    server = ThreadingHTTPServer((args.host, args.port), Handler)
    print(f"voice contract stub · http://{args.host}:{args.port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
