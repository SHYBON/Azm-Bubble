const fs = require('fs');
const zlib = require('zlib');
const path = process.argv[2];
const outDir = process.argv[3];
const buf = fs.readFileSync(path);
const u16 = (o) => buf.readUInt16LE(o);
const u32 = (o) => buf.readUInt32LE(o);
const e = buf.lastIndexOf(Buffer.from('PK\u0005\u0006'));
const count = u16(e + 10);
let p = u32(e + 16);
const entries = new Map();
for (let i = 0; i < count; i++) {
  if (u32(p) !== 0x02014b50) break;
  const nmLen = u16(p + 28);
  const extra = u16(p + 30);
  const cmt = u16(p + 32);
  entries.set(buf.toString('utf8', p + 46, p + 46 + nmLen), u32(p + 42));
  p += 46 + nmLen + extra + cmt;
}
function extract(lho) {
  const nl = u16(lho + 26);
  const el = u16(lho + 28);
  const method = u16(lho + 8);
  const csize = u32(lho + 18);
  const raw = buf.subarray(lho + 30 + nl + el, lho + 30 + nl + el + csize);
  return method === 0 ? Buffer.from(raw) : zlib.inflateRawSync(raw);
}
fs.mkdirSync(outDir, { recursive: true });
const report = [];
for (const [name, lho] of entries) {
  if (!/mipmap|launcher/.test(name) && !/^res\//.test(name)) continue;
  const data = extract(lho);
  if (data.length < 24 || data.readUInt32BE(0) !== 0x89504e47) continue;
  const w = data.readUInt32BE(16);
  const h = data.readUInt32BE(20);
  if (![48, 72, 96, 144, 192, 512].includes(w)) continue;
  const safe = name.replace(/[^a-z0-9]/gi, '_');
  fs.writeFileSync(outDir + '/' + safe, data);
  report.push({ name, w, h, bytes: data.length, sha: hash(data) });
}
function hash(b) {
  const c = require('crypto');
  return c.createHash('sha256').update(b).digest('hex').slice(0, 16);
}
console.table(report);
