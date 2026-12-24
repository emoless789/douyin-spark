'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const {
  passportEncrypt,
  buildSdkSourceInfo,
  passportSign,
  genSWebId,
  genMsToken,
  buildCheckQrconnect,
  buildIdentityToken,
  buildImSend,
} = require('../src/douyin');
const { createSigner } = require('../src/signer');

const signer = createSigner();

test('passportEncrypt XORs each UTF-8 byte with 5, hex without zero padding', () => {
  assert.equal(passportEncrypt('abc'), '646766');
  assert.equal(passportEncrypt('\u0001'), '4');
  assert.equal(passportEncrypt('中'), 'e1bda8');
});

test('genSWebId has the verify_<base36 ms>_... shape and encodes the current time', () => {
  const id = genSWebId();
  assert.match(
    id,
    /^verify_[0-9a-z]+_[0-9A-Za-z]{8}_[0-9A-Za-z]{4}_4[0-9A-Za-z]{3}_[89ab][0-9A-Za-z]{3}_[0-9A-Za-z]{12}$/,
  );
  const ms = parseInt(id.split('_')[1], 36);
  assert.ok(Math.abs(ms - Date.now()) < 5000, `timestamp off: ${ms}`);
});

test('genMsToken is 164 URL-safe base64 characters', () => {
  assert.match(genMsToken(), /^[A-Za-z0-9_-]{163}=$/);
});

test('buildSdkSourceInfo is passport-encrypted fingerprint JSON', () => {
  const enc = buildSdkSourceInfo();
  assert.match(enc, /^[0-9a-f]+$/);
  assert.equal(enc.length % 2, 0);
  const plain = Buffer.from(
    enc.match(/../g).map((h) => parseInt(h, 16) ^ 5),
  ).toString('utf8');
  const info = JSON.parse(plain);
  assert.equal(info.hardwareConcurrency, 24);
  assert.equal(info.performance.navigationTiming.guleStart, 520.5);
  assert.equal(typeof info.performance.timeOrigin, 'number');
  assert.match(info.browser.t, /^\d{13}$/);
  assert.ok(info.webgl.renderer.includes('ANGLE'));
});

test('passportSign covers the first 10 sorted keys and the sorted body', () => {
  const query = [
    ['zeta', '9'],
    ['sign', 'ignored'],
    ['alpha', '1'],
    ['beta', '2'],
    ['gamma', '3'],
    ['delta', '4'],
    ['epsilon', '5'],
    ['eta', '6'],
    ['theta', '7'],
    ['iota', '8'],
    ['kappa', '10'],
    ['lambda', '11'],
  ];
  const body = [
    ['b', 'x'],
    ['a', 'y'],
  ];
  const top = [
    'alpha=1',
    'beta=2',
    'delta=4',
    'epsilon=5',
    'eta=6',
    'gamma=3',
    'iota=8',
    'kappa=10',
    'lambda=11',
    'theta=7',
  ];
  const plain = `${top.join('&')}&a=y&b=x&app_key=163e7ce78d58971a41f5b969996d85c2`;
  const expected = crypto.createHash('sha256').update(plain, 'utf8').digest('hex');
  const { sign, qs } = passportSign(query, body);
  assert.equal(sign, expected);
  assert.equal(
    qs,
    passportEncrypt('alpha,beta,delta,epsilon,eta,gamma,iota,kappa,lambda,theta'),
  );
});

test('buildCheckQrconnect produces a signed browser-shaped request', () => {
  const fp = genSWebId();
  const req = buildCheckQrconnect({ fp, token: 'tok123' }, signer);
  assert.ok(req.url.startsWith('https://www.douyin.com/passport/web/check_qrconnect/?'));
  const u = new URL(req.url);
  assert.equal(u.searchParams.get('fp'), fp);
  assert.equal(u.searchParams.get('verifyFp'), fp);
  assert.equal(u.searchParams.get('request_host'), 'https%3A%2F%2Fwww.douyin.com');
  assert.equal(u.searchParams.get('p_bd'), '1.0.1.19-fix.01');
  assert.match(u.searchParams.get('p_no'), /^[0-9a-f]{64}$/);
  assert.match(u.searchParams.get('biz_trace_id'), /^[0-9a-f]{8}$/);
  assert.match(u.searchParams.get('msToken'), /^[A-Za-z0-9_-]{163}=$/);
  assert.ok(u.searchParams.get('account_sdk_source_info').length > 200);
  assert.match(u.searchParams.get('a_bogus'), /^[A-Za-z0-9+/_-]+=*$/);
  assert.ok(u.searchParams.get('a_bogus').length > 100);
  assert.equal(
    req.body,
    'need_logo=false&is_frontier=true&token=tok123&is_new_login=1&next=https%3A%2F%2Fwww.douyin.com&need_short_url=true',
  );
  // sign/qs must match the raw parameters carried in the URL and body.
  const { sign, qs } = passportSign(
    [...u.searchParams.entries()],
    [...new URLSearchParams(req.body).entries()],
  );
  assert.equal(u.searchParams.get('sign'), sign);
  assert.equal(u.searchParams.get('qs'), qs);
});

test('buildIdentityToken signs the GET query and returns the trace id', () => {
  const req = buildIdentityToken({ cookie: 'ttwid=abc' }, signer);
  assert.ok(
    req.url.startsWith('https://www.douyin.com/passport/safe/get_identity_security_token/?'),
  );
  const u = new URL(req.url);
  assert.match(req.biz_trace_id, /^[0-9a-f]{8}$/);
  assert.equal(u.searchParams.get('biz_trace_id'), req.biz_trace_id);
  assert.equal(u.searchParams.get('passport_jssdk_version'), '4.2.3');
  assert.match(u.searchParams.get('msToken'), /^[A-Za-z0-9_-]{163}=$/);
  assert.ok(u.searchParams.get('a_bogus').length > 100);
});

test('buildImSend signs the protobuf body and includes fp/verifyFp/msToken', () => {
  const body = Buffer.from([0x08, 0x01, 0x12, 0x02, 0x68, 0x69]);
  const req = buildImSend(
    { fp: 'verify_x', body_b64: body.toString('base64'), cookie: 'sessionid=1' },
    signer,
  );
  assert.ok(req.url.startsWith('https://imapi.douyin.com/v1/message/send?'));
  const u = new URL(req.url);
  assert.deepEqual([...u.searchParams.keys()], ['msToken', 'verifyFp', 'fp', 'a_bogus']);
  assert.equal(u.searchParams.get('verifyFp'), 'verify_x');
  assert.equal(u.searchParams.get('fp'), 'verify_x');
  assert.match(u.searchParams.get('msToken'), /^[A-Za-z0-9_-]{163}=$/);
  assert.ok(u.searchParams.get('a_bogus').length > 100);
});

test('buildPasswordLogin encrypts account/password and signs query+body', () => {
  const { buildPasswordLogin, passportEncrypt } = require('../src/douyin');
  const signer = { sign: ({ url, body }) => ({ url: `${url}&a_bogus=fake`, body }) };
  const out = buildPasswordLogin({ account: '13800000000', password: 'secret', fp: 'verify_test' }, signer);
  const u = new URL(out.url);
  assert.equal(u.pathname, '/passport/web/user/login/');
  assert.equal(u.searchParams.get('fp'), 'verify_test');
  assert.equal(u.searchParams.get('verifyFp'), 'verify_test');
  assert.ok(u.searchParams.get('sign'));
  assert.ok(u.searchParams.get('qs'));
  assert.ok(u.searchParams.get('msToken'));
  const b = new URLSearchParams(out.body);
  assert.equal(b.get('account'), passportEncrypt('13800000000'));
  assert.equal(b.get('password'), passportEncrypt('secret'));
  assert.equal(b.get('mix_mode'), '1');
  assert.equal(b.get('fixed_mix_mode'), '1');
  assert.ok(out.headers['bd-ticket-guard-ree-public-key']);
  assert.ok(out.headers['x-tt-session-dtrait']);
});
