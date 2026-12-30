'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { formatHttpLog, formatDuration, clientIp } = require('../src/http/access_log');
const { createSigner } = require('../src/emulation/signer');

test('formatDuration matches the Rust access log units', () => {
  assert.equal(formatDuration(820), '820µs');
  assert.equal(formatDuration(1514), '1.514ms');
  assert.equal(formatDuration(2031000), '2.031s');
});

test('formatHttpLog renders the Gin-style Rust layout with the signature type', () => {
  const line = formatHttpLog({
    method: 'GET',
    path: '/healthz',
    status: 200,
    latencyUs: 1514,
    ip: '127.0.0.1',
    sign: '-',
    target: null,
    ansi: false,
    now: new Date(2026, 11, 24, 10, 27, 7),
  });
  assert.equal(
    line,
    '[HTTP] 2026/12/24 - 10:27:07 | 200 |       1.514ms |       127.0.0.1 | GET     "/healthz" | sign=-',
  );
});

test('formatHttpLog shows the signed upstream request for /sign', () => {
  const line = formatHttpLog({
    method: 'POST',
    path: '/sign',
    status: 200,
    latencyUs: 3412,
    ip: '127.0.0.1',
    sign: 'bdms-a_bogus',
    target: 'POST https://www.douyin.com/passport/web/check_qrconnect/',
    ansi: false,
    now: new Date(2026, 11, 25, 20, 30, 12),
  });
  assert.equal(
    line,
    '[HTTP] 2026/12/25 - 20:30:12 | 200 |       3.412ms |       127.0.0.1 | POST    "/sign" | sign=bdms-a_bogus target=POST https://www.douyin.com/passport/web/check_qrconnect/',
  );
});

test('formatHttpLog colors status, method and signature type when ansi is enabled', () => {
  const line = formatHttpLog({
    method: 'POST',
    path: '/im/send',
    status: 400,
    latencyUs: 500,
    ip: '127.0.0.1',
    sign: 'pure-a_bogus+ticket-guard',
    target: null,
    ansi: true,
    now: new Date(2026, 11, 25, 20, 30, 12),
  });
  assert.ok(line.startsWith('\x1b[35m[HTTP]\x1b[0m '));
  assert.ok(line.includes('\x1b[33m 400 \x1b[0m'));
  assert.ok(line.includes('\x1b[36mPOST   \x1b[0m'));
  assert.ok(line.includes('sign=\x1b[36mpure-a_bogus+ticket-guard\x1b[0m'));
});

test('clientIp strips the IPv4-mapped IPv6 prefix', () => {
  assert.equal(clientIp({ socket: { remoteAddress: '::ffff:127.0.0.1' } }), '127.0.0.1');
  assert.equal(clientIp({ socket: { remoteAddress: '::1' } }), '::1');
  assert.equal(clientIp({}), '-');
});

test('signer.signMode reports pure for IM write endpoints and bdms otherwise', () => {
  const signer = createSigner();
  assert.equal(signer.signMode('https://imapi.douyin.com/v1/message/send?fp=x'), 'pure');
  assert.equal(signer.signMode('https://www.douyin.com/passport/web/check_qrconnect/?fp=x'), 'bdms');
  assert.equal(signer.signMode('https://imapi.douyin.com/v1/other'), 'bdms');
});
