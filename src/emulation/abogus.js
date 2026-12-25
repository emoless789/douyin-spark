'use strict';

// Pure-JS Douyin a_bogus generator (bdms 1.0.1.19 payload layout), ported from
// the public reverse-engineered implementation (cv-cat/DouYin_Spider
// utils/ab_pure.py). Running bdms in Node's shim produces environment-dependent
// header fields that the live IM send endpoint rejects; this implementation
// lets us pin the values captured from the real headed browser session
// (IM page: aid 6383, pageId 6241, sdk_version 1, sdk_minor 4, l40 103).

const crypto = require('node:crypto');

const SALT = 'dhzx';
const FORTNIGHT_EPOCH = 1721836800000;
const RC4_KEY_BYTE = 211;

const ALPHABET_S3 = 'ckdp1h4ZKsUB80/Mfvw36XIgR25+WQAlEi7NLboqYTOPuzmFjJnryx9HVGDaStCe';
const ALPHABET_S4 = 'Dkdpgh2ZmsQB80/MfvV36XI1R45-WUAlEixNLwoqYTOPuzKFjJnry79HbGcaStCe';

const A98_PERM = [
  34, 44, 56, 61, 73, 29, 70, 45, 35, 49, 38, 66, 51, 68, 28, 48, 64, 47,
  30, 71, 26, 55, 31, 69, 59, 40, 62, 63, 27, 72, 41, 74, 57, 52, 42, 39,
  33, 67, 53, 43, 65, 46, 36, 24, 60, 32, 79, 80, 84, 85,
];
const Z148_R_MASKS = [145, 66, 44];
const Z148_IN_MASKS = [110, 189, 211];
const Z146_MASK_A = 170;
const Z146_MASK_B = 85;

// ---- SM3 ----------------------------------------------------------------
const _IV = [0x7380166f, 0x4914b2b9, 0x172442d7, 0xda8a0600, 0xa96f30bc, 0x163138aa, 0xe38dee4d, 0xb0fb0e4e];

function rotl32(x, n) {
  n &= 31;
  x >>>= 0;
  return ((x << n) | (x >>> (32 - n))) >>> 0;
}
function p0(x) {
  return (x ^ rotl32(x, 9) ^ rotl32(x, 17)) >>> 0;
}
function p1(x) {
  return (x ^ rotl32(x, 15) ^ rotl32(x, 23)) >>> 0;
}
function sm3Compress(v, block) {
  const w = new Array(68);
  const w1 = new Array(64);
  for (let i = 0; i < 16; i++) {
    w[i] = ((block[i * 4] << 24) | (block[i * 4 + 1] << 16) | (block[i * 4 + 2] << 8) | block[i * 4 + 3]) >>> 0;
  }
  for (let j = 16; j < 68; j++) {
    w[j] = (p1((w[j - 16] ^ w[j - 9] ^ rotl32(w[j - 3], 15)) >>> 0) ^ rotl32(w[j - 13], 7) ^ w[j - 6]) >>> 0;
  }
  for (let j = 0; j < 64; j++) w1[j] = (w[j] ^ w[j + 4]) >>> 0;
  let [a, b, c, d, e, f, g, h] = v;
  for (let j = 0; j < 64; j++) {
    const tj = j < 16 ? 0x79cc4519 : 0x7a879d8a;
    const ss1 = rotl32((rotl32(a, 12) + e + rotl32(tj, j)) >>> 0, 7);
    const ss2 = (ss1 ^ rotl32(a, 12)) >>> 0;
    const ff = j < 16 ? (a ^ b ^ c) : ((a & b) | (a & c) | (b & c));
    const gg = j < 16 ? (e ^ f ^ g) : ((e & f) | (~e & g));
    const tt1 = (ff + d + ss2 + w1[j]) >>> 0;
    const tt2 = (gg + h + ss1 + w[j]) >>> 0;
    d = c;
    c = rotl32(b, 9);
    b = a;
    a = tt1;
    h = g;
    g = rotl32(f, 19);
    f = e;
    e = p0(tt2);
  }
  return [a ^ v[0], b ^ v[1], c ^ v[2], d ^ v[3], e ^ v[4], f ^ v[5], g ^ v[6], h ^ v[7]].map((x) => x >>> 0);
}
function sm3Hash(input) {
  const msg = Array.from(typeof input === 'string' ? Buffer.from(input, 'utf8') : input);
  const bitLen = msg.length * 8;
  msg.push(0x80);
  while (msg.length % 64 !== 56) msg.push(0);
  // Python: bit_len.to_bytes(8, "big")
  for (let i = 7; i >= 0; i--) msg.push(Number((BigInt(bitLen) >> BigInt(i * 8)) & 0xffn));
  let v = _IV.slice();
  for (let i = 0; i < msg.length; i += 64) v = sm3Compress(v, msg.slice(i, i + 64));
  const out = new Uint8Array(32);
  for (let i = 0; i < 8; i++) {
    out[i * 4] = (v[i] >>> 24) & 0xff;
    out[i * 4 + 1] = (v[i] >>> 16) & 0xff;
    out[i * 4 + 2] = (v[i] >>> 8) & 0xff;
    out[i * 4 + 3] = v[i] & 0xff;
  }
  return out;
}

// ---- helpers ------------------------------------------------------------
function b64Custom(data, alphabet) {
  const out = [];
  for (let i = 0; i < data.length; i += 3) {
    const chunk = data.slice(i, i + 3);
    const n = chunk.length;
    const b = [chunk[0] || 0, chunk[1] || 0, chunk[2] || 0];
    const v = ((b[0] << 16) | (b[1] << 8) | b[2]) >>> 0;
    const idx = [(v >>> 18) & 63, (v >>> 12) & 63, (v >>> 6) & 63, v & 63];
    if (n === 1) out.push(alphabet[idx[0]], alphabet[idx[1]], '=', '=');
    else if (n === 2) out.push(alphabet[idx[0]], alphabet[idx[1]], alphabet[idx[2]], '=');
    else out.push(alphabet[idx[0]], alphabet[idx[1]], alphabet[idx[2]], alphabet[idx[3]]);
  }
  return out.join('');
}

function rc4Variant(key, data) {
  const sbox = [];
  for (let x = 0; x < 256; x++) sbox.push(255 - x);
  let j = 0;
  for (let i = 0; i < 256; i++) {
    j = (j * sbox[i] + j + key[i % key.length]) % 256;
    const t = sbox[i]; sbox[i] = sbox[j]; sbox[j] = t;
  }
  const out = [];
  let i = 0;
  j = 0;
  for (const b of data) {
    i = (i + 1) % 256;
    j = (j + sbox[i]) % 256;
    const t = sbox[i]; sbox[i] = sbox[j]; sbox[j] = t;
    out.push((b ^ sbox[(sbox[i] + sbox[j]) % 256]) & 0xffff);
  }
  return out;
}

function strToBytes(s) {
  const out = [];
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c & 0xff00) { out.push(c >> 8, c & 255); } else { out.push(c); }
  }
  return out;
}
function leBytes(value, count) {
  const out = [];
  const v = BigInt(value);
  for (let i = 0; i < count; i++) out.push(Number((v >> BigInt(8 * i)) & 255n));
  return out;
}
function toInt32(x) {
  x &= 0xffffffff;
  return x >= 0x80000000 ? x - 0x100000000 : x;
}
function z146Blend(c0, c1, r0, r1) {
  return [
    ((r0 & Z146_MASK_A) | (c0 & Z146_MASK_B)) & 255,
    ((r0 & Z146_MASK_B) | (c0 & Z146_MASK_A)) & 255,
    ((r1 & Z146_MASK_A) | (c1 & Z146_MASK_B)) & 255,
    ((r1 & Z146_MASK_B) | (c1 & Z146_MASK_A)) & 255,
  ];
}
function z148Expand(arr, randFn) {
  const out = [];
  const n = arr.length;
  let i = 0;
  while (i < n) {
    if (i + 2 < n) {
      const r = Math.floor(randFn() * 1000) & 255;
      const b0 = ((r & Z148_R_MASKS[0]) | (arr[i] & Z148_IN_MASKS[0])) & 255;
      const b1 = ((r & Z148_R_MASKS[1]) | (arr[i + 1] & Z148_IN_MASKS[1])) & 255;
      const b2 = ((r & Z148_R_MASKS[2]) | (arr[i + 2] & Z148_IN_MASKS[2])) & 255;
      const b3 = ((arr[i] & Z148_R_MASKS[0]) | (arr[i + 1] & Z148_R_MASKS[1]) | (arr[i + 2] & Z148_R_MASKS[2])) & 255;
      out.push(b0, b1, b2, b3);
    } else {
      out.push(arr[i] & 255);
      if (i + 1 < n && arr[i + 1]) out.push(arr[i + 1] & 255);
    }
    i += 3;
  }
  return out;
}
function escapeDigest(digest, idx, reserved, fallback, force) {
  let v = idx < digest.length ? digest[idx] : fallback;
  while (v === reserved) {
    idx += 1;
    v = idx < digest.length ? digest[idx] : fallback;
  }
  return force ? reserved : v;
}
function z143RandOffset(randFn) {
  // Chrome offset is 0.
  return Math.floor(randFn() * 40);
}
function z144Check(randFn, flags) {
  if (flags & 64) {
    const r = Math.floor(randFn() * 109);
    return r + 110 + (r % 2);
  }
  const r = Math.floor(randFn() * 240);
  return r > 109 ? r + (r % 2) + 1 : r;
}
function z145PermissionsBits(randFn) {
  const base = Math.floor(randFn() * 255) & 77;
  return base | 2 | 16 | 32 | 128;
}
function z149CounterBucket(counter) {
  if (counter > 10745) return 3;
  if (counter > 1283) return 4;
  if (counter > 139) return 5;
  return 6;
}
function envFlagsByte(ua) {
  return 1 | ((/firefox/i.test(ua) ? 1 : 0) << 5);
}

const DEFAULTS = {
  aid: 6383,
  pageId: 6241,
  // Captured from the headed Chrome chat session where message/send succeeded.
  sdkVersion: 1,
  sdkMinor: 4,
  l40: 103,
  l41: 0,
  l42: 0,
  geo: [1440, 900, 1456, 1034, 1440, 900, 1440, 900],
};

let config = { ...DEFAULTS };

function configure(overrides = {}) {
  config = { ...config, ...overrides, geo: overrides.geo || config.geo };
}
function resetConfig() {
  config = { ...DEFAULTS, geo: DEFAULTS.geo.slice() };
}

class PureABogusSigner {
  constructor({ fixed = false, ua = null, fixedNowMs = null, fixedRandSeq = null, fixedCounter = null } = {}) {
    this.fixed = fixed;
    this.ua = ua || '';
    this.counter = fixedCounter != null ? fixedCounter : 2;
    this.fixedNowMs = fixedNowMs;
    this.fixedRandSeq = fixedRandSeq;
    this.fixedRandIndex = 0;
    this.offsetName = 'Chrome';
  }
  _now() {
    return this.fixedNowMs != null ? this.fixedNowMs : Date.now();
  }
  _rand() {
    if (this.fixedRandSeq) {
      const idx = this.fixedRandIndex;
      this.fixedRandIndex += 1;
      if (idx < this.fixedRandSeq.length) return this.fixedRandSeq[idx];
    }
    return Math.random();
  }
  signQuery(query, _body = '', host = 'www.douyin.com') {
    void host;
    const { aid, pageId, sdkVersion, sdkMinor, l40, l41, l42, geo } = config;
    const v129 = sdkVersion;
    const v14 = sdkMinor;
    this.fixedRandIndex = 0;
    const L = {};
    this.counter += 1;
    L[12] = 3;
    const t = this._now();
    L[14] = t;
    const h1 = sm3Hash(sm3Hash(Buffer.from(query + SALT, 'utf8')));
    const h2 = sm3Hash(sm3Hash(Buffer.from(_body + SALT, 'utf8')));
    const uaKey = [v129 >> 8, v129 % 256, v14 % 256];
    const uaCipher = rc4Variant(uaKey, Array.from(Buffer.from(this.ua.trim(), 'utf8')));
    const hUa = sm3Hash(Buffer.from(b64Custom(uaCipher.map((x) => x & 255), ALPHABET_S3), 'utf8'));
    const ink = t - 1;
    L[23] = [3, 82];
    L[24] = 41;
    L[25] = [1, 0, 1, 0, 1];
    L[26] = Math.trunc((t - FORTNIGHT_EPOCH) / 1000 / 60 / 60 / 24 / 14);
    L[27] = z149CounterBucket(this.counter);
    L[28] = 3; // non-fixed closure_t == t
    for (let i = 0; i < 6; i++) L[29 + i] = leBytes(t, 6)[i];
    const v129le = leBytes(v129, 2);
    L[35] = v129le[0]; L[36] = v129le[1];
    const flags = envFlagsByte(this.ua);
    L[37] = [0, 0, 0, 0, flags];
    const flagsLe = leBytes(flags, 2);
    L[38] = flagsLe[0]; L[39] = flagsLe[1];
    L[40] = l40; L[41] = l41; L[42] = l42;
    L[43] = 0;
    const v14le = leBytes(v14, 4);
    for (let i = 0; i < 4; i++) L[44 + i] = v14le[i];
    L[48] = h1[9]; L[49] = h1[18];
    L[51] = escapeDigest(h1, 3, 11, 12, Boolean(flags & 2));
    L[52] = h2[10]; L[53] = h2[19];
    L[55] = escapeDigest(h2, 4, 8, 9, Boolean(flags & 4));
    L[56] = hUa[11]; L[57] = hUa[21];
    L[59] = escapeDigest(hUa, 5, 12, 13, Boolean(flags & 8));
    const inkLe = leBytes(ink, 6);
    for (let i = 0; i < 6; i++) L[60 + i] = inkLe[i];
    L[66] = L[12];
    const pageIdLe = leBytes(pageId, 4);
    for (let i = 0; i < 4; i++) L[67 + i] = pageIdLe[i];
    const aidLe = leBytes(aid, 4);
    for (let i = 0; i < 4; i++) L[71 + i] = aidLe[i];
    const geoStr = geo.join('|') + '|Win32';
    L[77] = strToBytes(geoStr);
    L[78] = L[77].length;
    const lonLe = leBytes(L[78], 2);
    L[79] = lonLe[0]; L[80] = lonLe[1];
    L[81] = String((t + 3) & 255) + ',';
    L[82] = strToBytes(L[81]);
    L[83] = L[82].length;
    const l83Le = leBytes(L[83], 2);
    L[84] = l83Le[0]; L[85] = l83Le[1];
    const v6 = this._rand() * 65535;
    let a8 = z146Blend(L[25][0], L[25][1], Math.trunc(v6) & 255, (Math.trunc(v6) >> 8) & 255);
    this._rand();
    a8 = a8.concat(z146Blend(L[25][2], L[25][3], z144Check(() => this._rand(), flags), z145PermissionsBits(() => this._rand())));
    L[86] = a8;
    let chk = 0;
    for (const b of a8.concat(
      [24, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 38, 39, 40, 41, 42, 43,
        44, 45, 46, 47, 48, 49, 51, 52, 53, 55, 56, 57, 59, 60, 61, 62, 63, 64,
        65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 79, 80, 84, 85].map((s) => L[s]),
    )) chk ^= b;
    L[87] = toInt32(chk);
    const a98 = A98_PERM.map((s) => L[s]).concat(L[77], L[82], [L[87]]);
    L[88] = a98;
    const hr0 = Math.trunc(this._rand() * 65535) & 255;
    L[89] = z146Blend(3, 82, hr0, z143RandOffset(() => this._rand()));
    const plain = a8.concat(z148Expand(a98, () => this._rand()));
    const cipher = rc4Variant([RC4_KEY_BYTE], plain.map((x) => x & 0xffff));
    return b64Custom(L[89].concat(cipher.map((c) => c & 255)), ALPHABET_S4);
  }
  sign(url, body = '', host = null) {
    const u = new URL(url);
    return this.signQuery(u.search.replace(/^\?/, ''), body, host || u.hostname);
  }
}

function generateABogus(url, { ua, body = '', host = 'www.douyin.com' } = {}) {
  const signer = new PureABogusSigner({ fixed: false, ua });
  return signer.sign(url, body, host);
}

module.exports = {
  sm3Hash,
  b64Custom,
  rc4Variant,
  PureABogusSigner,
  generateABogus,
  configure,
  resetConfig,
  DEFAULTS,
};
