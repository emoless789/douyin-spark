'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const { buildBlob, buildSessionDtraitHeader } = require('../src/emulation/dtrait');
const { REE_PUBLIC_KEY, PRIVATE_KEY_HEX, clientDataCookie, buildSendGuardHeaders } = require('../src/emulation/ticket_guard');

// Stand-in for the server certificate public key (CN=ecies-server) the browser
// caches in localStorage and uses as the ECDH peer.
const serverPeer = crypto.createECDH('prime256v1');
serverPeer.generateKeys();
const SERVER_PEER_POINT = serverPeer.getPublicKey(null, 'uncompressed').toString('base64');

function serverDataCookie(clientCert = REE_PUBLIC_KEY) {
  const raw = JSON.stringify({
    ticket: 'hash.test-ticket',
    ts_sign: 'ts.2.test-ts-sign',
    client_cert: `pub.${clientCert}`,
    create_time: 1,
  });
  return encodeURIComponent(Buffer.from(raw, 'utf8').toString('base64'));
}

test('dtrait blob matches the reference device profile', () => {
  assert.equal(
    buildBlob(),
    'IAAAAADQIC0FVqIh4kBm/yLQO48ZI0f7Q3wkUnQhRSUtc6pZJoXtgvcnqvUbwih5/ufyKR3SnsMqMtFjyisa3jq/LEbrp0It3oooWy5hrZ6JLzYf+ukwKpioVDEAAAAAMjEcNh4zi/GgODQpsnJ0NRJqRnA2hZHFNjcbzZ0NOFhf5lQ5ucywezqnDTbrO0LJZ5885hwJCj2jCBC6Pmza2e8/6hH+lkBcuWKWRwEp4hc=',
  );
});

test('x-tt-session-dtrait has d0_<rsa>_<aes> shape and reuses the session key', () => {
  const a = buildSessionDtraitHeader('/v1/message/send');
  const b = buildSessionDtraitHeader('/v1/message/send');
  const pa = a.split('_');
  const pb = b.split('_');
  assert.equal(pa.length, 3);
  assert.equal(pa[0], 'd0');
  assert.equal(pa[1].length, 344);
  assert.equal(pa[1], pb[1], 'RSA-encrypted AES key should be stable within a process');
  assert.notEqual(pa[2], pb[2], 'AES payload (IV) should differ per call');
  assert.ok(pa[2].length > 300);
});

test('ticket-guard headers and client-data cookie', () => {
  assert.equal(REE_PUBLIC_KEY.length, 88);
  const h = buildSendGuardHeaders();
  assert.deepEqual(Object.keys(h).sort(), [
    'bd-ticket-guard-ree-public-key',
    'bd-ticket-guard-version',
    'bd-ticket-guard-web-sign-type',
    'bd-ticket-guard-web-version',
    'x-tt-session-dtrait',
  ]);
  assert.equal(h['bd-ticket-guard-version'], '2');
  assert.equal(h['bd-ticket-guard-web-version'], '2');
  assert.equal(h['bd-ticket-guard-web-sign-type'], '0');
  const decoded = JSON.parse(Buffer.from(decodeURIComponent(clientDataCookie()), 'base64').toString('utf8'));
  assert.equal(decoded['bd-ticket-guard-ree-public-key'], REE_PUBLIC_KEY);
  assert.equal(decoded['bd-ticket-guard-web-version'], 2);
});

test('with server_data the guard headers carry a signed client-data', () => {
  const cookie = `bd_ticket_guard_server_data=${serverDataCookie(REE_PUBLIC_KEY)}`;
  const h = buildSendGuardHeaders('/v1/message/send', cookie, {
    peerPoint: SERVER_PEER_POINT,
    timestamp: 1798010000,
  });
  assert.equal(h['bd-ticket-guard-web-sign-type'], '1');
  assert.equal(h['bd-ticket-guard-web-version'], '2');
  const raw = JSON.parse(Buffer.from(h['bd-ticket-guard-client-data'], 'base64').toString('utf8'));
  assert.equal(raw.ts_sign, 'ts.2.test-ts-sign');
  assert.equal(raw.req_content, 'ticket,path,timestamp');
  assert.equal(raw.timestamp, 1798010000);
  assert.equal(raw.t_trust, 1);
  assert.match(raw.req_sign, /^[A-Za-z0-9+/]+=*$/);

  // The HMAC must be keyed with the server certificate ECDH peer, not the
  // client's own public key from server_data.client_cert.
  const ecdh = crypto.createECDH('prime256v1');
  ecdh.setPrivateKey(Buffer.from(PRIVATE_KEY_HEX, 'hex'));
  const shared = ecdh.computeSecret(Buffer.from(SERVER_PEER_POINT, 'base64'));
  const key = Buffer.from(crypto.hkdfSync('sha256', shared, Buffer.alloc(32), Buffer.alloc(0), 32));
  const expected = crypto
    .createHmac('sha256', key)
    .update('ticket=hash.test-ticket&path=/v1/message/send&timestamp=1798010000')
    .digest('base64');
  assert.equal(raw.req_sign, expected);

  const h2 = buildSendGuardHeaders('/passport/safe/get_identity_security_token/', cookie, {
    peerPoint: SERVER_PEER_POINT,
    timestamp: 1798010000,
  });
  const raw2 = JSON.parse(Buffer.from(h2['bd-ticket-guard-client-data'], 'base64').toString('utf8'));
  assert.notEqual(h['bd-ticket-guard-client-data'], h2['bd-ticket-guard-client-data']);
  assert.notEqual(raw.req_sign, raw2.req_sign);
  assert.equal(h2['x-tt-session-dtrait'].length, 840);
});

test('with server_data but no server cert the request fails loudly', () => {
  const cookie = `bd_ticket_guard_server_data=${serverDataCookie(REE_PUBLIC_KEY)}`;
  assert.throws(() => buildSendGuardHeaders('/v1/message/send', cookie), /server certificate missing/);
});
