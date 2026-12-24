'use strict';

// Douyin web SDK request fields: the browser-shaped passport queries,
// passport's XOR-5 obfuscation, passport `sign`/`qs`, `account_sdk_source_info`,
// `s_v_web_id` and `msToken`. All of it is generated here so the whole
// protocol-side surface (including bdms `a_bogus`) lives in one place and
// changes together when Douyin updates its web SDK.

const crypto = require('node:crypto');
const { buildSendGuardHeaders, clientDataCookie, CONFIG_MS_TOKEN } = require('./ticket_guard');

const SDK_APP_KEY = '163e7ce78d58971a41f5b969996d85c2';
// `sign` covers the first N alphabetically sorted query keys.
const SDK_SIGN_LIMIT = 10;
const SKIP_SIGN_KEYS = new Set(['sign', 'qs', 'msToken', 'a_bogus']);
const NEXT = 'https://www.douyin.com';
const IMAPI = 'https://imapi.douyin.com';
const BASE36_DIGITS = '0123456789abcdefghijklmnopqrstuvwxyz';
const MS_TOKEN_CHARS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';
const S_WEB_ID_CHARS = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz';

function randomChars(n, charset) {
  let out = '';
  for (let i = 0; i < n; i++) out += charset[crypto.randomInt(charset.length)];
  return out;
}

function randomHex(bytes) {
  return crypto.randomBytes(bytes).toString('hex');
}

function base36(ms) {
  let n = BigInt(ms);
  if (n === 0n) return '0';
  let s = '';
  while (n > 0n) {
    s = BASE36_DIGITS[Number(n % 36n)] + s;
    n /= 36n;
  }
  return s;
}

function genMsToken() {
  // Browser-issued tokens are 164-char URL-safe base64 (163 chars + '=').
  return `${randomChars(163, MS_TOKEN_CHARS)}=`;
}

// One msToken per signer process (browser page session): the identity-token
// call and the message/send call both carry the same value.
let sessionMsToken = null;
function getSessionMsToken() {
  if (CONFIG_MS_TOKEN) return CONFIG_MS_TOKEN;
  if (!sessionMsToken) sessionMsToken = genMsToken();
  return sessionMsToken;
}

// `verify_<base36 ms>_<8>_<4>_4<3>_<89ab><3>_<12>`; also sent as fp/verifyFp.
function genSWebId(nowMs = Date.now()) {
  const g1 = randomChars(8, S_WEB_ID_CHARS);
  const g2 = randomChars(4, S_WEB_ID_CHARS);
  const g3 = `4${randomChars(3, S_WEB_ID_CHARS)}`;
  const g4 = `${'89ab'[crypto.randomInt(4)]}${randomChars(3, S_WEB_ID_CHARS)}`;
  const g5 = randomChars(12, S_WEB_ID_CHARS);
  return `verify_${base36(nowMs)}_${g1}_${g2}_${g3}_${g4}_${g5}`;
}

// passport's field obfuscation: each UTF-8 byte XOR 5, lowercase hex, no
// zero padding (JS `toString(16)` style).
function passportEncrypt(text) {
  const bytes = Buffer.from(String(text), 'utf8');
  let out = '';
  for (const b of bytes) out += (b ^ 5).toString(16);
  return out;
}

const pad = (n, w) => String(n).padStart(w, '0');

// account_sdk_source_info: browser fingerprint JSON, passport-encrypted.
// Key order matches the Rust serde_json output it replaces (alphabetical).
function buildSdkSourceInfo(nowMs = Date.now()) {
  const info = {
    automation: { c: '0000', p: '0000000', p1: '0', s: '00000000', s1: '00000000' },
    browser: {
      bit_helper: false,
      bit_protocol: 'false',
      t: `${pad(crypto.randomInt(10000), 4)}${pad(crypto.randomInt(1_000_000_000), 9)}`,
    },
    hardwareConcurrency: 24,
    innerHeight: 900,
    innerWidth: 1440,
    outerHeight: 990,
    outerWidth: 1440,
    performance: {
      navigationTiming: {
        decodedBodySize: 1000000,
        entryType: 'navigation',
        guleDuration: 8.5,
        guleStart: 520.5,
        initiatorType: 'navigation',
        name: 'https://www.douyin.com/?recommend=1',
        renderBlockingStatus: 'non-blocking',
        serverTiming: 'inner,tt_agw,cdn-cache,edge,origin',
      },
      timeOrigin: nowMs - 20000.5,
      usedJSHeapSize: 150000000,
    },
    plugins: 5,
    shelldriver: false,
    webdriver: false,
    webgl: {
      renderer: 'ANGLE (NVIDIA, NVIDIA GeForce RTX 5060 Laptop GPU (0x00002D59) Direct3D11 vs_5_0 ps_5_0, D3D11)',
      vendor: 'Google Inc. (NVIDIA)',
    },
  };
  return passportEncrypt(JSON.stringify(info));
}

function sortPairs(pairs) {
  return [...pairs].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

// passport `sign`/`qs`: sha256 over the first 10 sorted query keys (raw
// values), the sorted body, and the app key; qs is passportEncrypt of the
// comma-joined key list.
function passportSign(query, body) {
  const signable = sortPairs(query.filter(([k]) => !SKIP_SIGN_KEYS.has(k)));
  const top = signable.slice(0, SDK_SIGN_LIMIT);
  const keys = top.map(([k]) => k);
  const qstr = top.map(([k, v]) => `${k}=${v}`).join('&');
  const bstr = sortPairs(body)
    .map(([k, v]) => `${k}=${v}`)
    .join('&');
  const plain = `${qstr}&${bstr}&app_key=${SDK_APP_KEY}`;
  const sign = crypto.createHash('sha256').update(plain, 'utf8').digest('hex');
  const qs = passportEncrypt(keys.join(','));
  return { sign, qs };
}

function form(pairs) {
  return new URLSearchParams(pairs).toString();
}

/**
 * Signed `check_qrconnect` request: full browser-shaped passport query with
 * fp/verifyFp, account_sdk_source_info, p_ts/p_no/biz_trace_id, sign/qs,
 * msToken and a_bogus.
 *
 * @returns {{url: string, body: string}}
 */
function buildCheckQrconnect({ fp, token, next }, signer) {
  const nextUrl = next || NEXT;
  const nowMs = Date.now();
  const params = [
    ['passport_jssdk_version', '3.4.9'],
    ['passport_jssdk_type', 'normal'],
    ['is_from_ttaccountsdk', '1'],
    ['aid', '6383'],
    ['language', 'zh'],
    ['account_app_language', 'zh-CN'],
    ['is_from_iesaccountsaas', '1'],
    ['p_ui', '2.4.10'],
    ['p_ca', '4.0.26'],
    ['p_ca_real', '1.0.0.938'],
    ['fp', fp],
    ['verifyFp', fp],
    ['account_sdk_source', 'web'],
    ['account_sdk_source_info', buildSdkSourceInfo(nowMs)],
    ['p_js_v', '3.4.9'],
    ['p_js_t', 'pro'],
    ['p_zt', '3.3.30'],
    ['p_ver', '1.1.4-beta.5'],
    ['p_ver_real', '0'],
    // Raw value is already URL-encoded; it gets percent-encoded once more
    // on the wire, exactly like the browser request.
    ['request_host', 'https%3A%2F%2Fwww.douyin.com'],
    ['p_bd', '1.0.1.19-fix.01'],
    ['p_ts', String(nowMs)],
    ['p_no', randomHex(32)],
    ['biz_trace_id', randomHex(4)],
    ['is_new_login', '1'],
  ];
  const bodyPairs = [
    ['need_logo', 'false'],
    ['is_frontier', 'true'],
    ['token', token],
    ['is_new_login', '1'],
    ['next', nextUrl],
    ['need_short_url', 'true'],
  ];

  const { sign, qs } = passportSign(params, bodyPairs);
  const all = [...params, ['sign', sign], ['qs', qs], ['msToken', getSessionMsToken()]];
  const unsigned = `${NEXT}/passport/web/check_qrconnect/?${form(all)}`;
  const body = form(bodyPairs);
  const signed = signer.sign({
    url: unsigned,
    method: 'POST',
    body,
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
  });
  return { url: signed.url, body };
}

/**
 * Signed `get_identity_security_token` URL (GET). `biz_trace_id` is also
 * returned so the caller can mirror it in `x-tt-passport-trace-id`.
 *
 * @returns {{url: string, biz_trace_id: string}}
 */
function buildIdentityToken({ cookie, timestamp }, signer) {
  const idPath = '/passport/safe/get_identity_security_token/';
  const biz = randomHex(4);
  const query = form([
    ['passport_jssdk_version', '4.2.3'],
    ['passport_jssdk_type', 'lite'],
    ['is_from_ttaccountsdk', '1'],
    ['aid', '6383'],
    ['language', 'zh'],
    ['scene', 'web_im'],
    ['auto_retry_req', '0'],
    ['skip_verify', 'false'],
    ['identity_token_force_get_tag', '0'],
    ['biz_trace_id', biz],
    ['id_token_version', '1.2.10'],
    ['msToken', getSessionMsToken()],
  ]);
  const unsigned = `${NEXT}/passport/safe/get_identity_security_token/?${query}`;
  const signed = signer.sign({
    url: unsigned,
    method: 'GET',
    headers: {},
    cookie: cookie || '',
  });
  return {
    url: signed.url,
    biz_trace_id: biz,
    headers: buildSendGuardHeaders(idPath, cookie || '', { timestamp }),
  };
}

/**
 * Signed `imapi` message/send URL (POST protobuf). The protobuf body is passed
 * as base64 so bdms signs the exact bytes handed to the server. Returns the
 * security-SDK headers/cookies the browser attaches to this write endpoint.
 *
 * @returns {{url: string, headers: Record<string,string>, cookies: Record<string,string>}}
 */
function buildImSend({ fp, body_b64, cookie, timestamp }, signer) {
  // bdms signs the URL query it receives and appends a_bogus at the end.
  // Live browser capture / replay shows the signed query is exactly
  // `msToken -> verifyFp -> fp` (a_bogus appended last).
  const unsigned = `${IMAPI}/v1/message/send?${form([
    ['msToken', getSessionMsToken()],
    ['verifyFp', fp],
    ['fp', fp],
  ])}`;
  const signed = signer.sign({
    url: unsigned,
    method: 'POST',
    body_b64,
    headers: { 'Content-Type': 'application/x-protobuf' },
    cookie: cookie || '',
  });
  return {
    url: signed.url,
    headers: buildSendGuardHeaders('/v1/message/send', cookie || '', { timestamp }),
    cookies: {
      bd_ticket_guard_client_data: clientDataCookie(),
      bd_ticket_guard_client_web_domain: '2',
    },
  };
}

/**
 * Signed password-login request: POST /passport/web/user/login/.
 * `account` (phone/email/username) and `password` are XOR-5 hex encrypted
 * fields; the form carries `mix_mode`/`fixed_mix_mode` as the web SDK does.
 *
 * @returns {{url: string, body: string, headers: Record<string,string>}}
 */
function buildPasswordLogin({ account, password, fp, cookie }, signer) {
  const path = '/passport/web/user/login/';
  const nowMs = Date.now();
  const params = [
    ['passport_jssdk_version', '3.4.9'],
    ['passport_jssdk_type', 'normal'],
    ['is_from_ttaccountsdk', '1'],
    ['aid', '6383'],
    ['language', 'zh'],
    ['account_app_language', 'zh-CN'],
    ['is_from_iesaccountsaas', '1'],
    ['p_ui', '2.4.10'],
    ['p_ca', '4.0.26'],
    ['p_ca_real', '1.0.0.938'],
    ['fp', fp],
    ['verifyFp', fp],
    ['account_sdk_source', 'web'],
    ['account_sdk_source_info', buildSdkSourceInfo(nowMs)],
    ['p_js_v', '3.4.9'],
    ['p_js_t', 'pro'],
    ['p_zt', '3.3.30'],
    ['p_ver', '1.1.4-beta.5'],
    ['p_ver_real', '0'],
    ['request_host', 'https%3A%2F%2Fwww.douyin.com'],
    ['p_bd', '1.0.1.19-fix.01'],
    ['p_ts', String(nowMs)],
    ['p_no', randomHex(32)],
    ['biz_trace_id', randomHex(4)],
  ];
  const bodyPairs = [
    ['account', passportEncrypt(account)],
    ['password', passportEncrypt(password)],
    ['mix_mode', '1'],
    ['fixed_mix_mode', '1'],
  ];
  const { sign, qs } = passportSign(params, bodyPairs);
  const all = [...params, ['sign', sign], ['qs', qs], ['msToken', getSessionMsToken()]];
  const unsigned = `${NEXT}${path}?${form(all)}`;
  const body = form(bodyPairs);
  const signed = signer.sign({
    url: unsigned,
    method: 'POST',
    body,
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    cookie: cookie || '',
  });
  return {
    url: signed.url,
    body,
    headers: buildSendGuardHeaders(path, cookie || ''),
  };
}

module.exports = {
  SDK_APP_KEY,
  SDK_SIGN_LIMIT,
  genMsToken,
  getSessionMsToken,
  genSWebId,
  passportEncrypt,
  buildSdkSourceInfo,
  passportSign,
  buildCheckQrconnect,
  buildIdentityToken,
  buildPasswordLogin,
  buildImSend,
};
