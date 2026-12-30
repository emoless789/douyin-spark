'use strict';

// dtrait 设备特征 blob（@byted/uc-secure-dtrait-core 的内层数据）。
// 纯算法实现，参考公开逆向资料移植；profile 是一份真实 Chrome 设备的采样，
// 渲染类特征（canvas/WebGL/audio/字体等）用采样时得到的 murmur3 值。

const crypto = require('node:crypto');
const fs = require('node:fs');
const { CHROME_UA, SCREEN } = require('./shim');

// Guard material path from `signer.guard_key_file` in backend/config.yml.
const GUARD_ENV_FILE = require('../config').signer.guardKeyFile;

const STR_TAGS = {};
for (let n = 1; n <= 34; n++) STR_TAGS[n] = n <= 33 ? 31 + n : 71;

// 真实 Chrome 设备档案（来源：cv-cat/DouYin_Spider utils/dtrait_profile.json）。
// 与 shim/probe 的浏览器环境保持一致：UA、屏幕尺寸、核心数、内存等必须同源，
// 否则 x-tt-session-dtrait 里的指纹会和请求头/IM envelope 互相矛盾。
const PROFILE = {
  reserved: 0,
  dtrait_type: 1,
  version: 0,
  bools: { 1: false, 2: false, 3: false, 4: true, 5: false, 6: true, 7: true, 8: false, 9: false, 10: false },
  render_hashes: {
    1: 755324578, 2: 3795871487, 3: 3493564185, 4: 1207649148, 5: 1383342405,
    6: 762554969, 7: 2246935287, 8: 2868190146, 9: 2046748658, 10: 500342467,
    13: 1189848898, 20: 2347868216, 21: 699560564, 22: 308954736, 23: 2240922934,
    24: 466459917, 25: 1482679892, 26: 3117199483, 33: 1555653270, 34: 19522071,
  },
  downlink: 10,
  effective_type: '4g',
  language: 'zh-CN',
  languages: ['zh-CN'],
  str16_list: [],
  vendor: 'Google Inc.',
  platform: 'Win32',
  str17_tail: 'undefined',
  str18_list: [],
  ua: CHROME_UA,
  locale: 'zh-CN',
  timezone: 'Asia/Shanghai',
  notification_permission: 'default',
  str29_head: '10',
  device_memory: 16,
  hardware_concurrency: 24,
  max_touch_points: 10,
  avail_height: SCREEN.height,
  avail_left: 0,
  avail_top: 0,
  avail_width: SCREEN.width,
  screen_height: SCREEN.height,
  screen_width: SCREEN.width,
  color_depth: 24,
  pixel_depth: 24,
  device_pixel_ratio: 1,
};

function murmur3_32(text, seed = 0) {
  const data = typeof text === 'string' ? Buffer.from(text, 'utf8') : text;
  const c1 = 0xcc9e2d51;
  const c2 = 0x1b873593;
  let h = seed >>> 0;
  const n = Math.floor(data.length / 4) * 4;
  for (let i = 0; i < n; i += 4) {
    let k = data.readUInt32LE(i);
    k = Math.imul(k, c1) >>> 0;
    k = ((k << 15) | (k >>> 17)) >>> 0;
    k = Math.imul(k, c2) >>> 0;
    h ^= k;
    h = ((h << 13) | (h >>> 19)) >>> 0;
    h = (Math.imul(h, 5) + 0xe6546b64) >>> 0;
  }
  let k = 0;
  const tail = data.subarray(n);
  for (let i = 0; i < tail.length; i++) k |= tail[i] << (8 * i);
  if (tail.length) {
    k = Math.imul(k, c1) >>> 0;
    k = ((k << 15) | (k >>> 17)) >>> 0;
    k = Math.imul(k, c2) >>> 0;
    h ^= k;
  }
  h ^= data.length;
  h ^= h >>> 16;
  h = Math.imul(h, 0x85ebca6b) >>> 0;
  h ^= h >>> 13;
  h = Math.imul(h, 0xc2b2ae35) >>> 0;
  h ^= h >>> 16;
  return h >>> 0;
}

function mathFeatures() {
  const tan = Math.tan(-1e300);
  // Use the reference device's sampled literals: V8's Math.atanh can differ
  // from Python's math.atanh by 1 ULP in the last digit.
  const atanh = 0.5493061443340549;
  const atanhPf = 0.5493061443340549;
  const cos = Math.cos(10.000000000123);
  const sin = Math.sin(-1e300);
  const powPi = Math.pow(Math.PI, -100);
  // V8 的 Math.expm1(1) 比其它实现高 1 ULP，这里使用采样到的准确字面量。
  const expm1 = 1.7182818284590453;
  return {
    11: `${tan},${atanh},${atanhPf},${cos}`,
    12: `${expm1},${powPi},${sin},${tan}`,
  };
}

function computedFeatures(p) {
  return {
    ...mathFeatures(),
    14: `${p.downlink},${p.effective_type}`,
    15: `${p.language},${p.languages.join(',')}`,
    16: `${p.str16_list.join(',')},${p.vendor}`,
    17: `${p.platform},${p.str17_tail}`,
    18: p.str18_list.join(','),
    19: p.ua,
    27: `${p.locale}+${p.timezone}`,
    28: p.notification_permission,
    29: `${p.str29_head},${p.device_memory},${p.hardware_concurrency},${p.max_touch_points}`,
    30: `${p.avail_height},${p.avail_left},${p.avail_top},${p.avail_width}`,
    31: `${p.screen_height},${p.screen_width}`,
    32: `${p.color_depth},${p.pixel_depth},${p.device_pixel_ratio}`,
  };
}

function boolBuffer(bools) {
  const keys = Object.keys(bools).map(Number);
  if (!keys.length) return Buffer.alloc(0);
  const maxIdx = Math.max(...keys);
  const buf = Buffer.alloc((Math.floor(maxIdx / 32) + 1) * 5);
  for (const n of keys.sort((a, b) => a - b)) {
    if (n % 32 === 0) buf[Math.floor(n / 32)] = Math.floor(n / 8);
    if (bools[n]) {
      const idx = 5 * (Math.floor(n / 32) + 1) - Math.floor((n % 32) / 8) - 1;
      buf[idx] |= 1 << (n % 8);
    }
  }
  return buf;
}

function buildBlob(profile = PROFILE, accessType = 0) {
  const head =
    ((profile.reserved & 0x3) << 6) |
    ((profile.dtrait_type & 0x1) << 5) |
    ((accessType & 0x1) << 4) |
    (profile.version & 0xf);
  const values = { ...profile.render_hashes };
  for (const [n, s] of Object.entries(computedFeatures(profile))) values[n] = murmur3_32(s, 0);
  const body = [];
  for (let n = 1; n <= 34; n++) {
    body.push(STR_TAGS[n]);
    const v = values[n] >>> 0;
    body.push((v >>> 24) & 0xff, (v >>> 16) & 0xff, (v >>> 8) & 0xff, v & 0xff);
  }
  const blob = Buffer.concat([Buffer.from([head]), boolBuffer(profile.bools), Buffer.from(body)]);
  return blob.toString('base64');
}

// 登录页 zero.js 内置的 d0 RSA 公钥（PKCS#1 PEM），不随页面下发。
const BUILTIN_PK1_B64 =
  'LS0tLS1CRUdJTiBSU0EgUFVCTElDIEtFWS0tLS0tCk1JSUJDZ0tDQVFFQTQrZHZ2WTd1' +
  'TStvcGMrbkxHL0R1bVNlRm83YVZjSW0xTE8rbVVJcldwclJ6UDBhMUdwRVEKNHF0TzlN' +
  'UmYvbHdFSXgzOCs0Qlo0WE9HemV2VnR1VXZmSU9VRTdBVHRRVzdGS0pmNVBuU0xDSTYv' +
  'azB2bDFGQwpMVVNWbUVQNnFQSnJJalo0elhvcWkzeXVOWisxb2RiUkEvL0dIZ2NnU3l5' +
  'eWFMcXp3amtwV0dYb3VNWW12WXNTCnBway9mdjJFV0FCc3RQTnhXYTRFT0JDYWRUVVBr' +
  'WE5RNzZOQkVQOXh6ZkpTMjB3aUR2MW9TL3ZLdnJTVXBXY0oKbmF6a2tCdnFRYmJBcVZi' +
  'UUZURi9EUGlrcHB1NlpUNmxHSVh2SktDcmVlRmlIQTJxSzZ0UzE4U1dWSFc5QVJ6MQor' +
  'cGpCMWVxSUlZdG9oV3BUMkI0ME9DNE84dFZlQkFuYmlRSURBUUFCCi0tLS0tRU5EIFJT' +
  'QSBQVUJMSUMgS0VZLS0tLS0=';
const PK1_PEM = Buffer.from(BUILTIN_PK1_B64, 'base64').toString('ascii');
const PK1_VERSION = 'd0';
const TRAIT_SDK_VERSION = '1.0.0.16';

let cachedBlob = null;
let sessionKeyHex = null;
let encryptedSessionKey = null;

// The dtrait blob is a device fingerprint sampled from the real browser session
// (canvas/WebGL/audio/font hashes etc.). A statically ported profile is only a
// fallback: when the guard file (signer.guard_key_file) carries `dtrait_blob` (captured from the
// browser's own DTraitSDK), use that exact blob so the header matches the
// session's original device fingerprint.
function readConfiguredBlob() {
  if (!GUARD_ENV_FILE) return null;
  try {
    const cfg = JSON.parse(fs.readFileSync(GUARD_ENV_FILE, 'utf8'));
    const blob = cfg && cfg.dtrait_blob;
    if (typeof blob === 'string' && blob.length >= 100 && /^[A-Za-z0-9+/]+={0,2}$/.test(blob)) {
      return blob;
    }
  } catch {
    // fall back to the built-in profile
  }
  return null;
}

function getDtraitBlob() {
  if (!cachedBlob) cachedBlob = readConfiguredBlob() || buildBlob(PROFILE);
  return cachedBlob;
}

/**
 * x-tt-session-dtrait: <pk1_version>_<b64(RSA_PKCS1v15(pk1, key_hex))>_<b64(iv + AES-128-CBC(payload))>
 * The AES key (key_hex) is reused for the process, matching a browser page session;
 * each call gets a fresh IV for the request path and timestamp.
 */
function buildSessionDtraitHeader(path, { timestamp } = {}) {
  if (!sessionKeyHex) {
    sessionKeyHex = crypto.randomBytes(16).toString('hex');
    encryptedSessionKey = crypto.publicEncrypt(
      { key: PK1_PEM, padding: crypto.constants.RSA_PKCS1_PADDING },
      Buffer.from(sessionKeyHex, 'utf8'),
    );
  }
  const key = Buffer.from(sessionKeyHex, 'hex');
  const iv = crypto.randomBytes(16);
  const payload = {
    dtrait: getDtraitBlob(),
    timestamp: Math.floor(timestamp ?? Date.now() / 1000),
    sdkVersion: TRAIT_SDK_VERSION,
    path,
  };
  const cipher = crypto.createCipheriv('aes-128-cbc', key, iv);
  const enc = Buffer.concat([cipher.update(JSON.stringify(payload), 'utf8'), cipher.final()]);
  const part1 = encryptedSessionKey.toString('base64');
  const part2 = Buffer.concat([iv, enc]).toString('base64');
  return `${PK1_VERSION}_${part1}_${part2}`;
}

module.exports = { PROFILE, STR_TAGS, murmur3_32, computedFeatures, buildBlob, buildSessionDtraitHeader, getDtraitBlob };
