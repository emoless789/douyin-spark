'use strict';

// bd-ticket-guard headers / cookies for the Secsdk-protected write calls
// (passport identity token, imapi message/send).
//
// The browser generates a P-256 keypair, registers its public key through the
// bd_ticket_guard_client_data cookie before login, and the server returns
// bd_ticket_guard_server_data (ticket, ts_sign, client_cert). Protected calls
// then carry a per-request `bd-ticket-guard-client-data` signed with
// HMAC-SHA256 using ECDH(client private key, server cert public key) + HKDF.
//
// Note: `bd_ticket_guard_server_data.client_cert` is the CLIENT's certificate
// (it matches bd_ticket_guard_client_data's ree-public-key). The ECDH peer is
// the browser's cached server certificate, stored in localStorage under
// `security-sdk/s_sdk_server_cert_key` (CN=ecies-server), exported to the guard
// config as `server_cert_pem`.

const crypto = require('node:crypto');
const fs = require('node:fs');
const { buildSessionDtraitHeader } = require('./dtrait');

// Optional external key material:
// {
//   "private_key_pem": "<P-256 PEM>",
//   "ms_token": "...",
//   "server_cert_pem": "<X.509 server cert PEM>",
//   "trusted_timestamp": false
// }
// Used when the session was established by a real browser (its
// bd_ticket_guard server_data is bound to that browser's key and server cert).
let GUARD_CONFIG = {};
const GUARD_KEY_FILE = require('../config').signer.guardKeyFile;
if (GUARD_KEY_FILE) {
  try { GUARD_CONFIG = JSON.parse(fs.readFileSync(GUARD_KEY_FILE, 'utf8')); }
  catch (err) { console.error('[signer] failed to read signer.guard_key_file:', err.message); }
}

const ecdh = crypto.createECDH('prime256v1');
let REE_PUBLIC_KEY;
if (GUARD_CONFIG.private_key_pem) {
  const keyObj = crypto.createPrivateKey(GUARD_CONFIG.private_key_pem);
  const priv = Buffer.from(keyObj.export({ format: 'jwk' }).d, 'base64url');
  ecdh.setPrivateKey(priv);
  REE_PUBLIC_KEY = ecdh.getPublicKey(null, 'uncompressed').toString('base64');
} else {
  ecdh.generateKeys();
  REE_PUBLIC_KEY = ecdh.getPublicKey(null, 'uncompressed').toString('base64');
}
const PRIVATE_KEY_HEX = ecdh.getPrivateKey('hex');
const CONFIG_MS_TOKEN = typeof GUARD_CONFIG.ms_token === 'string' ? GUARD_CONFIG.ms_token : '';
// The browser security SDK enables trusted timestamp by default and emits
// `t_trust: 1`; allow opting out with `"trusted_timestamp": false`.
const TRUSTED_TIMESTAMP = GUARD_CONFIG.trusted_timestamp !== false;

// Uncompressed P-256 point (65 bytes, base64) of the server certificate used
// as the ECDH peer, exactly like the browser security SDK's getServerCert().
let SERVER_PEER_POINT = null;
if (typeof GUARD_CONFIG.server_cert_pem === 'string' && GUARD_CONFIG.server_cert_pem) {
  try {
    const cert = new crypto.X509Certificate(GUARD_CONFIG.server_cert_pem);
    const spki = cert.publicKey.export({ format: 'der', type: 'spki' });
    const point = spki.subarray(spki.length - 65);
    if (point.length !== 65 || point[0] !== 0x04) throw new Error('not an uncompressed P-256 SPKI');
    SERVER_PEER_POINT = point.toString('base64');
  } catch (err) {
    console.error('[signer] failed to parse server_cert_pem:', err.message);
  }
}

/** bd_ticket_guard_client_data cookie value (URL-encoded base64 JSON). */
function clientDataCookie() {
  const payload = {
    'bd-ticket-guard-version': 2,
    'bd-ticket-guard-iteration-version': 1,
    'bd-ticket-guard-ree-public-key': REE_PUBLIC_KEY,
    'bd-ticket-guard-web-version': 2,
  };
  const raw = JSON.stringify(payload);
  return encodeURIComponent(Buffer.from(raw, 'utf8').toString('base64'));
}

function parseCookie(cookieHeader, name) {
  for (const part of String(cookieHeader || '').split(';')) {
    const item = part.trim();
    if (!item.startsWith(`${name}=`)) continue;
    return item.slice(name.length + 1);
  }
  return '';
}

function decodeServerData(cookieHeader) {
  const raw = parseCookie(cookieHeader, 'bd_ticket_guard_server_data');
  if (!raw) return null;
  try {
    const json = Buffer.from(decodeURIComponent(raw), 'base64').toString('utf8');
    const data = JSON.parse(json);
    if (!data || !data.ticket || !data.ts_sign || !String(data.client_cert || '').startsWith('pub.')) return null;
    return data;
  } catch {
    return null;
  }
}

function ticketGuardVersion(tsSign) {
  return String(tsSign || '').startsWith('ts.1') ? '1' : '2';
}

/**
 * Headers for a protected request path.
 * With server_data present (normal post-login flow) this includes the
 * per-request signed bd-ticket-guard-client-data; otherwise it falls back to
 * the client-public-key-only header set.
 *
 * @param {string} [path]
 * @param {string} [cookieHeader]
 * @param {{timestamp?: number, peerPoint?: string}} [options] `timestamp` is
 *   Unix seconds; pass the server-calibrated time when available. `peerPoint`
 *   overrides the configured server certificate public key (tests only).
 */
function buildSendGuardHeaders(path = '/v1/message/send', cookieHeader = '', options = {}) {
  const server = decodeServerData(cookieHeader);
  const base = {
    'bd-ticket-guard-ree-public-key': REE_PUBLIC_KEY,
    'bd-ticket-guard-version': '2',
    'bd-ticket-guard-web-version': server ? ticketGuardVersion(server.ts_sign) : '2',
    'bd-ticket-guard-web-sign-type': '0',
    'x-tt-session-dtrait': buildSessionDtraitHeader(path),
  };
  if (!server) return base;

  const peerPoint = options.peerPoint || SERVER_PEER_POINT;
  if (!peerPoint) {
    throw new Error(
      'ticket-guard server certificate missing: put the browser\'s ' +
      '`security-sdk/s_sdk_server_cert_key` cert into signer.guard_key_file (backend/config.yml) as server_cert_pem',
    );
  }
  const shared = ecdh.computeSecret(Buffer.from(peerPoint, 'base64'));
  const ecdhKey = Buffer.from(crypto.hkdfSync('sha256', shared, Buffer.alloc(32), Buffer.alloc(0), 32));
  const timestamp = Number.isInteger(options.timestamp)
    ? options.timestamp
    : Math.floor(Date.now() / 1000);
  const signData = `ticket=${server.ticket}&path=${path}&timestamp=${timestamp}`;
  const reqSign = crypto.createHmac('sha256', ecdhKey).update(signData).digest('base64');
  const payload = {
    ts_sign: server.ts_sign,
    req_content: 'ticket,path,timestamp',
    req_sign: reqSign,
  };
  if (typeof server.aes_sign_safari === 'string' && server.aes_sign_safari) {
    payload.aes_sign_safari = server.aes_sign_safari;
  }
  payload.timestamp = timestamp;
  // The browser sends t_trust:1 together with its trusted timestamp source.
  if (TRUSTED_TIMESTAMP) payload.t_trust = 1;
  const clientData = Buffer.from(JSON.stringify(payload), 'utf8').toString('base64');
  return {
    'bd-ticket-guard-client-data': clientData,
    'bd-ticket-guard-ree-public-key': REE_PUBLIC_KEY,
    'bd-ticket-guard-version': '2',
    'bd-ticket-guard-web-version': ticketGuardVersion(server.ts_sign),
    'bd-ticket-guard-web-sign-type': '1',
    'x-tt-session-dtrait': buildSessionDtraitHeader(path),
  };
}

module.exports = {
  REE_PUBLIC_KEY,
  PRIVATE_KEY_HEX,
  CONFIG_MS_TOKEN,
  SERVER_PEER_POINT,
  clientDataCookie,
  buildSendGuardHeaders,
  decodeServerData,
};
