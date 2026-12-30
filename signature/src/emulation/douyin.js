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
// Page `accessKey` baked into the chat page's action manager. Douyin rotates
// it with frontend releases; override it via `douyin.im_report_access_key`.
const IM_REPORT_ACCESS_KEY = 'VZcz8scZJMw3EQmQ5vvVoxPXiodEysQx';
const IM_REPORT_PATH = '/aweme/v1/im/consistency/action/report';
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
 * Browser-shaped passport query of `check_qrconnect`. `pVerReal` is
 * `1.0.0.444` on the post-verification poll (second-verification SDK version).
 */
function checkQrconnectParams(fp, nowMs, pVerReal) {
  // Official page (captured 2026-12-26): `ts` is UTC noon of the current day.
  const now = new Date(nowMs);
  const noonTs = String(
    Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate(), 12, 0, 0, 0) / 1000,
  );
  return [
    ['passport_jssdk_version', '3.4.25'],
    ['passport_jssdk_type', 'normal'],
    ['is_from_ttaccountsdk', '1'],
    ['aid', '6383'],
    ['language', 'zh'],
    ['account_app_language', 'zh-CN'],
    ['ts', noonTs],
    ['is_from_iesaccountsaas', '1'],
    ['p_ui', '2.4.28'],
    ['p_ca', '4.0.26'],
    ['p_ca_real', '1.0.0.1138'],
    ['fp', fp],
    ['verifyFp', fp],
    ['account_sdk_source', 'web'],
    ['account_sdk_source_info', buildSdkSourceInfo(nowMs)],
    ['p_js_v', '3.4.25'],
    ['p_js_t', 'pro'],
    ['p_zt', '3.3.44-beta.0'],
    ['p_ver', '1.1.4-beta.5'],
    ['p_ver_real', pVerReal],
    // Raw value is already URL-encoded; it gets percent-encoded once more
    // on the wire, exactly like the browser request.
    ['request_host', 'https%3A%2F%2Fwww.douyin.com'],
    ['p_bd', '1.0.1.19-fix.01'],
    ['p_ts', String(nowMs)],
    ['p_no', randomHex(32)],
    ['biz_trace_id', randomHex(4)],
    ['device_platform', 'web_app'],
  ];
}

function checkQrconnectBaseBody(token, nextUrl) {
  return [
    ['need_logo', 'false'],
    ['is_frontier', 'true'],
    ['token', token],
    ['is_new_login', '1'],
    ['next', nextUrl],
    ['need_short_url', 'true'],
  ];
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
  const params = checkQrconnectParams(fp, nowMs, '0');
  const bodyPairs = checkQrconnectBaseBody(token, nextUrl);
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
 * Fresh signed `check_qrconnect` poll sent after Douyin's 2046 second
 * verification completed (SMS or original-device QR).
 *
 * Working live clients re-poll with new `p_ts`/`p_no` nonces and
 * `p_ver_real=1.0.0.444`; the body carries the 2046 decision's `biz_params`
 * (`passport_mfa_retry_tag`, `std_verify_*`) and the completed
 * `std_verify_way`. Passport `sign`/`qs` cover only the original six body
 * fields - the retry fields are appended after signing - while `a_bogus`
 * covers the full body. The server releases the login on this fresh poll;
 * replaying the old signed request's stale nonces does not.
 *
 * @returns {{url: string, body: string}}
 */
function buildCheckQrconnectVerify({ fp, token, next, verify_way, biz_params }, signer) {
  const nextUrl = next || NEXT;
  const nowMs = Date.now();
  const params = checkQrconnectParams(fp, nowMs, '1.0.0.444');
  const basePairs = checkQrconnectBaseBody(token, nextUrl);
  const { sign, qs } = passportSign(params, basePairs);
  const bodyPairs = [...basePairs];
  if (biz_params && typeof biz_params === 'object' && !Array.isArray(biz_params)) {
    for (const [key, value] of Object.entries(biz_params)) {
      if (value == null || typeof value === 'object') continue;
      bodyPairs.push([key, String(value)]);
    }
  }
  bodyPairs.push(['std_verify_way', String(verify_way)]);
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
 * Replays the exact signed passport login request that produced a 2046
 * decision after second verification succeeds.
 *
 * The official API SDK marks the retry internally with `isResend`, strips it
 * before sending, and skips recomputing passport `sign`/`qs`/nonces. The wire
 * query therefore keeps the original signature and nonces; only the body gets
 * the verification fields appended, and bdms signs the resulting URL again.
 *
 * @returns {{url: string, body: string}}
 */
function buildSignedPassportReplay({ url, body, verify_way, biz_params }, endpointPath, signer) {
  const replay = new URL(url);
  if (
    replay.protocol !== 'https:' ||
    replay.hostname !== 'www.douyin.com' ||
    replay.pathname !== endpointPath
  ) {
    throw new Error(`replay url must be the signed ${endpointPath} endpoint`);
  }
  // Internal retry markers are never sent on the wire; a_bogus is re-signed
  // below after the body-related fields are appended.
  replay.searchParams.delete('isResend');
  replay.searchParams.delete('a_bogus');

  const bodyPairs = [...new URLSearchParams(body).entries()];
  if (biz_params && typeof biz_params === 'object' && !Array.isArray(biz_params)) {
    for (const [key, value] of Object.entries(biz_params)) {
      if (value == null || typeof value === 'object') continue;
      bodyPairs.push([key, String(value)]);
    }
  }
  bodyPairs.push(['std_verify_way', String(verify_way)]);
  const replayedBody = form(bodyPairs);

  const signed = signer.sign({
    url: replay.toString(),
    method: 'POST',
    body: replayedBody,
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
  });
  return { url: signed.url, body: replayedBody };
}

/**
 * Replays the signed `check_qrconnect` request that produced a 2046 decision.
 *
 * @returns {{url: string, body: string}}
 */
function buildCheckQrconnectReplay(replay, signer) {
  return buildSignedPassportReplay(replay, '/passport/web/check_qrconnect/', signer);
}

/**
 * Replays the signed primary-login `sms_login` request that produced a 2046
 * decision. The original query's passport `sign`/`qs`/nonces are kept; the
 * verification fields are appended to the body and `a_bogus` is re-signed.
 * Ticket-guard headers are refreshed for the retry like the initial POST.
 *
 * @returns {{url: string, body: string, headers: Record<string,string>}}
 */
function buildSmsLoginReplay({ url, body, verify_way, biz_params, cookie }, signer) {
  return {
    ...buildSignedPassportReplay(
      { url, body, verify_way, biz_params },
      '/passport/web/sms_login/',
      signer,
    ),
    headers: buildSendGuardHeaders('/passport/web/sms_login/', cookie || ''),
  };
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
 * Browser-shaped passport query shared by the signed login POSTs
 * (`user/login`, `send_code`, `sms_login`). `fp`/`verifyFp` identify the
 * device; the remaining fields are the web account SDK's usual envelope.
 */
function loginPassportParams(fp, nowMs) {
  return [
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
}

/**
 * Signs a passport login POST: browser query + `sign`/`qs`/`msToken` +
 * bdms `a_bogus`, plus the ticket-guard headers the web SDK attaches.
 */
function signedLoginPost({ path, fp, cookie, bodyPairs }, signer) {
  const nowMs = Date.now();
  const params = loginPassportParams(fp, nowMs);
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

/**
 * Signed password-login request: POST /passport/web/user/login/.
 * `account` (phone/email/username) and `password` are XOR-5 hex encrypted
 * fields; the form carries `mix_mode`/`fixed_mix_mode` as the web SDK does.
 *
 * @returns {{url: string, body: string, headers: Record<string,string>}}
 */
function buildPasswordLogin({ account, password, fp, cookie }, signer) {
  return signedLoginPost(
    {
      path: '/passport/web/user/login/',
      fp,
      cookie,
      bodyPairs: [
        ['account', passportEncrypt(account)],
        ['password', passportEncrypt(password)],
        ['mix_mode', '1'],
        ['fixed_mix_mode', '1'],
      ],
    },
    signer,
  );
}

/**
 * Signed primary-login SMS code request: POST /passport/web/send_code/.
 * Mirrors the web login SDK's `sendCodeRequest({ mobile })`: `type=24`
 * (login), `is6Digits=1`, and `mobile`/`type` XOR-5 hex encrypted with the
 * `mix_mode`/`fixed_mix_mode` markers produced by `encryptParams`.
 *
 * @returns {{url: string, body: string, headers: Record<string,string>}}
 */
function buildSendSmsCode({ mobile, fp, cookie }, signer) {
  return signedLoginPost(
    {
      path: '/passport/web/send_code/',
      fp,
      cookie,
      bodyPairs: [
        ['is6Digits', '1'],
        ['mix_mode', '1'],
        ['mobile', passportEncrypt(mobile)],
        ['type', passportEncrypt('24')],
        ['fixed_mix_mode', '1'],
      ],
    },
    signer,
  );
}

/**
 * Signed primary-login SMS submit: POST /passport/web/sms_login/.
 * Mirrors the web login SDK's `smsLoginRequest({ mobile, code })`: the
 * `service` target is the page `next`, and `mobile`/`code` are XOR-5 hex
 * encrypted with the `mix_mode`/`fixed_mix_mode` markers.
 *
 * @returns {{url: string, body: string, headers: Record<string,string>}}
 */
function buildSmsLogin({ mobile, code, fp, cookie }, signer) {
  return signedLoginPost(
    {
      path: '/passport/web/sms_login/',
      fp,
      cookie,
      bodyPairs: [
        ['service', NEXT],
        ['mix_mode', '1'],
        ['mobile', passportEncrypt(mobile)],
        ['code', passportEncrypt(code)],
        ['fixed_mix_mode', '1'],
      ],
    },
    signer,
  );
}

/**
 * Encrypted body of the pre-send consistency action report. The browser
 * registers each outgoing message's client_message_id here before
 * `message/send`; without it the send fails message validation (8610).
 *
 * Plaintext: JSON array with one `send_message` action carrying conv_id,
 * conv_short_id, client_msg_id, content_md5 (over the exact content string
 * sent in message/send field 4) and msg_type. Key is the 32 ASCII hex chars
 * of md5(`${access_key}#${uid}`); AES-256-GCM with a random 12-byte IV and no
 * AAD; payload = base64(iv || ciphertext || tag).
 */
function buildImReportBody({
  uid,
  conversation_id,
  conversation_short_id,
  client_message_id,
  content,
  message_type,
  access_key,
  action_time_ms,
}) {
  const key = access_key || IM_REPORT_ACCESS_KEY;
  const contentText = typeof content === 'string' ? content : JSON.stringify(content);
  const action = {
    action_time: action_time_ms == null ? Date.now() : Number(action_time_ms),
    action_type: 'send_message',
    action_params: {
      conv_id: String(conversation_id),
      conv_short_id: String(conversation_short_id),
      client_msg_id: String(client_message_id),
      content_md5: crypto.createHash('md5').update(contentText, 'utf8').digest('hex'),
      msg_type: Number(message_type),
    },
  };
  const plaintext = Buffer.from(JSON.stringify([action]), 'utf8');
  const encryptionKey = Buffer.from(
    crypto.createHash('md5').update(`${key}#${uid}`, 'utf8').digest('hex'),
    'ascii',
  );
  const iv = crypto.randomBytes(12);
  const cipher = crypto.createCipheriv('aes-256-gcm', encryptionKey, iv);
  const ciphertext = Buffer.concat([cipher.update(plaintext), cipher.final()]);
  const tag = cipher.getAuthTag();
  return JSON.stringify({
    access_key: key,
    payload: Buffer.concat([iv, ciphertext, tag]).toString('base64'),
  });
}

/**
 * Signed consistency action report request (POST JSON to www.douyin.com).
 * Must be sent before `message/send` with the same client_message_id and
 * content; returns the signed URL and the exact JSON body to post.
 *
 * @returns {{url: string, body: string}}
 */
function buildImReport({
  base,
  fp,
  uid,
  conversation_id,
  conversation_short_id,
  client_message_id,
  content,
  message_type,
  access_key,
  action_time_ms,
  cookie,
}, signer) {
  let origin = NEXT;
  if (base) {
    const parsed = new URL(base);
    if (
      parsed.protocol !== 'https:' ||
      !(parsed.hostname === 'douyin.com' || parsed.hostname.endsWith('.douyin.com'))
    ) {
      throw new Error('base must be an https URL on a douyin.com host');
    }
    origin = parsed.origin;
  }
  const body = buildImReportBody({
    uid,
    conversation_id,
    conversation_short_id,
    client_message_id,
    content,
    message_type,
    access_key,
    action_time_ms,
  });
  const unsigned = `${origin}${IM_REPORT_PATH}?${form([
    ['verifyFp', fp],
    ['fp', fp],
  ])}`;
  const signed = signer.sign({
    url: unsigned,
    method: 'POST',
    body,
    headers: { 'Content-Type': 'application/json' },
    cookie: cookie || '',
  });
  return { url: signed.url, body };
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
  buildCheckQrconnectVerify,
  buildCheckQrconnectReplay,
  buildSmsLoginReplay,
  buildIdentityToken,
  buildPasswordLogin,
  buildSendSmsCode,
  buildSmsLogin,
  buildImSend,
  buildImReport,
  buildImReportBody,
};
