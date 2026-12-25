'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { createSigner } = require('../src/emulation/signer');

const signer = createSigner();
const BASE = 'https://www.douyin.com/passport/web/check_qrconnect/?passport_jssdk_version=3.4.9&aid=6383&next=https%3A%2F%2Fwww.douyin.com';

test('signs a passport polling URL and appends a_bogus', () => {
  const result = signer.sign({
    url: BASE,
    method: 'POST',
    body: 'need_logo=false&is_frontier=true&token=test&is_new_login=1&next=https%3A%2F%2Fwww.douyin.com',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
  });
  assert.ok(result.a_bogus.length > 100, 'a_bogus looks too short');
  assert.match(result.a_bogus, /^[A-Za-z0-9+/_-]+=*$/);
  assert.ok(result.url.startsWith(BASE + '&'), 'signed URL must keep original query');
  assert.match(result.url, /[?&]a_bogus=/);
});

test('signatures are non-deterministic across calls', () => {
  const bodies = ['a', 'a'].map((body) => signer.sign({ url: BASE, method: 'POST', body }).a_bogus);
  assert.notEqual(bodies[0], bodies[1]);
});

test('signs aweme web API paths too', () => {
  const url = 'https://www.douyin.com/aweme/v1/web/im/conversation/list/?device_platform=webapp&aid=6383';
  const result = signer.sign({ url });
  assert.ok(result.a_bogus.length > 100);
});

test('refuses to sign paths outside the configured list', () => {
  assert.throws(
    () => signer.sign({ url: 'https://www.douyin.com/not-covered/path' }),
    /did not append a_bogus/,
  );
});
