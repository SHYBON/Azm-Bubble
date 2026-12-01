const fs = require('fs');

function readWav(file) {
  const b = fs.readFileSync(file);
  const sr = b.readUInt32LE(24), br = b.readUInt32LE(28), bits = b.readUInt16LE(34), ch = b.readUInt16LE(22);
  const bytes = bits / 8;
  const n = Math.floor((b.length - 44) / (bytes * ch));
  const out = new Float32Array(n);
  for (let i = 0; i < n; i++) out[i] = b.readInt16LE(44 + i * ch * bytes) / 32768;
  return { sr, ch, samples: out, dur: n / sr };
}

function f0Frame(x, sr, lo = 60, hi = 330) {
  let e = 0;
  for (let i = 0; i < x.length; i++) e += x[i] * x[i];
  if (e / x.length < 1e-4) return 0;
  const minLag = Math.floor(sr / hi), maxLag = Math.ceil(sr / lo);
  let best = 0, bestVal = 0;
  for (let lag = minLag; lag <= maxLag && lag < x.length; lag++) {
    let s = 0, na = 0, nb = 0;
    for (let i = 0; i + lag < x.length; i++) { s += x[i] * x[i + lag]; na += x[i] * x[i]; nb += x[i + lag] * x[i + lag]; }
    const c = s / (Math.sqrt(na * nb) || 1);
    if (c > bestVal) { bestVal = c; best = lag; }
  }
  return bestVal > 0.55 ? sr / best : 0;
}

const file = process.argv[2];
const { sr, samples, dur } = readWav(file);
const win = Math.floor(sr * 0.04), hop = Math.floor(sr * 0.02);
const vals = [];
for (let i = 0; i + win <= samples.length; i += hop) {
  const f = f0Frame(samples.subarray(i, i + win), sr);
  if (f > 0) vals.push(f);
}
vals.sort((a, b) => a - b);
const q = (p) => vals[Math.floor(p * (vals.length - 1))] || 0;
let rms = 0;
for (const s of samples) rms += s * s;
console.log(JSON.stringify({
  file: file.split('/').pop(), sr, dur: +dur.toFixed(2),
  voicedFrames: vals.length,
  f0_p10: Math.round(q(0.1)), f0_median: Math.round(q(0.5)), f0_p90: Math.round(q(0.9)),
  loudness: +Math.sqrt(rms / samples.length).toFixed(4)
}));
