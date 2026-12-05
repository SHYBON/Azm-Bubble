const fs = require('fs');
const zlib = require('zlib');

function decode(file) {
  const b = fs.readFileSync(file);
  let p = 8;
  let w = 0, h = 0, ct = 0, bd = 0, idat = [];
  let plte = null, trns = null;
  while (p < b.length) {
    const len = b.readUInt32BE(p);
    const type = b.toString('ascii', p + 4, p + 8);
    const data = b.subarray(p + 8, p + 8 + len);
    if (type === 'IHDR') {
      w = data.readUInt32BE(0); h = data.readUInt32BE(4);
      bd = data[8]; ct = data[9];
    } else if (type === 'IDAT') idat.push(Buffer.from(data));
    else if (type === 'PLTE') plte = Buffer.from(data);
    else if (type === 'tRNS') trns = Buffer.from(data);
    p += 12 + len;
  }
  const raw = zlib.inflateSync(Buffer.concat(idat));
  const ch = ct === 6 ? 4 : ct === 2 ? 3 : ct === 4 ? 2 : 1;
  const bpp = Math.max(1, (ch * bd) / 8);
  const stride = Math.ceil((w * ch * bd) / 8);
  let prev = Buffer.alloc(stride);
  const out = Buffer.alloc(h * stride);
  let q = 0;
  for (let y = 0; y < h; y++) {
    const f = raw[q++];
    const line = Buffer.from(raw.subarray(q, q + stride));
    q += stride;
    for (let x = 0; x < stride; x++) {
      const a = x >= bpp ? line[x - bpp] : 0;
      const bb = prev[x];
      const c = x >= bpp ? prev[x - bpp] : 0;
      let v = line[x];
      if (f === 1) v = (v + a) & 255;
      else if (f === 2) v = (v + bb) & 255;
      else if (f === 3) v = (v + ((a + bb) >> 1)) & 255;
      else if (f === 4) {
        const pr = a + bb - c;
        const pa = Math.abs(pr - a), pb = Math.abs(pr - bb), pc = Math.abs(pr - c);
        v = (v + (pa <= pb && pa <= pc ? a : pb <= pc ? bb : c)) & 255;
      }
      line[x] = v;
    }
    line.copy(out, y * stride);
    prev = line;
  }
  const px = [];
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const o = y * stride + x * bpp;
      if (ct === 6) px.push([out[o], out[o + 1], out[o + 2], out[o + 3]]);
      else if (ct === 2) px.push([out[o], out[o + 1], out[o + 2], 255]);
      else if (ct === 3) {
        const i = out[o] * 3;
        px.push([plte[i], plte[i + 1], plte[i + 2], trns && trns[out[o]] !== undefined ? trns[out[o]] : 255]);
      } else px.push([out[o], out[o], out[o], 255]);
    }
  }
  return { w, h, ct, px };
}

function stats(img) {
  let r = 0, g = 0, b = 0, bright = 0, opaque = 0;
  for (const [p0, p1, p2, p3] of img.px) {
    r += p0; g += p1; b += p2;
    if (p3 > 128) opaque++;
    if (p0 + p1 + p2 > 420 && p3 > 128) bright++;
  }
  const n = img.px.length;
  return {
    size: `${img.w}x${img.h}`,
    colorType: img.ct,
    meanRGB: [Math.round(r / n), Math.round(g / n), Math.round(b / n)],
    brightPct: +((100 * bright) / n).toFixed(1),
    opaquePct: +((100 * opaque) / n).toFixed(1),
  };
}

const pairs = process.argv.slice(2);
for (let i = 0; i < pairs.length; i += 2) {
  const a = decode(pairs[i]);
  const b = decode(pairs[i + 1]);
  let maxDiff = 0, sumDiff = 0;
  if (a.w === b.w && a.h === b.h) {
    for (let k = 0; k < a.px.length; k++) {
      for (let c = 0; c < 4; c++) {
        const d = Math.abs(a.px[k][c] - b.px[k][c]);
        maxDiff = Math.max(maxDiff, d);
        sumDiff += d;
      }
    }
  }
  console.log('A', pairs[i], stats(a));
  console.log('B', pairs[i + 1], stats(b));
  console.log('   pixel match:', a.w === b.w && a.h === b.h ? `maxChanDiff=${maxDiff} meanChanDiff=${(sumDiff / (a.px.length * 4)).toFixed(2)}` : 'SIZE MISMATCH');
}
