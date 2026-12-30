'use strict';

// Captured first so the uncaught-exception handlers below stay reachable after
// the shim hides `process` from bdms.
const PROC = process;

const fs = require('node:fs');
const http = require('node:http');

const { signer: settings } = require('../config');
const { createSigner } = require('../emulation/signer');
const { clientDataCookie } = require('../emulation/ticket_guard');
const {
  genSWebId,
  getSessionMsToken,
  buildCheckQrconnect,
  buildIdentityToken,
  buildPasswordLogin,
  buildImSend,
  buildImReport,
} = require('../emulation/douyin');

const HOST = settings.host;
const PORT = settings.port;
const TOKEN = settings.token;
const MAX_BODY = 64 * 1024;
const BASE64_RE = /^[A-Za-z0-9+/]*={0,2}$/;

class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

// Must run after HttpError is defined: loadBdms() replaces globalThis.Error
// with its fake browser Error, which returns a plain Error from `super()` and
// would make `err instanceof HttpError` false (turning every 4xx into a 500).
const signer = createSigner();

function isDouyinUrl(raw) {
  try {
    const u = new URL(raw);
    return u.protocol === 'https:' && (u.hostname === 'douyin.com' || u.hostname.endsWith('.douyin.com'));
  } catch {
    return false;
  }
}

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': Buffer.byteLength(body),
  });
  res.end(body);
}

function readJson(req) {
  return new Promise((resolve, reject) => {
    let size = 0;
    const chunks = [];
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > MAX_BODY) {
        reject(new HttpError(413, 'request body too large'));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => {
      const text = Buffer.concat(chunks).toString('utf8');
      if (!text) {
        resolve({});
        return;
      }
      try {
        const parsed = JSON.parse(text);
        if (parsed == null || typeof parsed !== 'object' || Array.isArray(parsed)) {
          reject(new HttpError(400, 'JSON body must be an object'));
          return;
        }
        resolve(parsed);
      } catch {
        reject(new HttpError(400, 'invalid JSON body'));
      }
    });
    req.on('error', reject);
  });
}

function authorized(req) {
  if (!TOKEN) return true;
  const header = req.headers.authorization || '';
  if (header === `Bearer ${TOKEN}`) return true;
  return req.headers['x-signer-token'] === TOKEN;
}

function requireString(value, name, { optional = false } = {}) {
  if (value == null && optional) return;
  if (typeof value !== 'string' || !value) {
    throw new HttpError(400, `${name} must be a non-empty string`);
  }
}

function requireTimestamp(value) {
  if (value == null) return;
  if (!Number.isInteger(value) || value <= 0) {
    throw new HttpError(400, 'timestamp must be a positive integer (Unix seconds)');
  }
}

async function route(req, res) {
  const url = new URL(req.url, 'http://localhost');

  if (req.method === 'GET' && url.pathname === '/healthz') {
    sendJson(res, 200, { ok: true, service: 'douyin-fire-signer', bdms: signer.version, ua: signer.ua });
    return;
  }

  if (req.method === 'GET' && url.pathname === '/s_v_web_id') {
    sendJson(res, 200, { s_v_web_id: genSWebId() });
    return;
  }

  if (req.method === 'GET' && url.pathname === '/ms_token') {
    sendJson(res, 200, { ms_token: getSessionMsToken() });
    return;
  }

  if (req.method === 'GET' && url.pathname === '/ticket_guard') {
    sendJson(res, 200, {
      cookies: {
        bd_ticket_guard_client_data: clientDataCookie(),
        bd_ticket_guard_client_web_domain: '2',
      },
    });
    return;
  }

  if (req.method !== 'POST') {
    sendJson(res, 404, { error: 'not found' });
    return;
  }
  if (!authorized(req)) {
    sendJson(res, 401, { error: 'unauthorized' });
    return;
  }
  const payload = await readJson(req);

  if (url.pathname === '/sign') {
    const { url: target, method, body, body_b64, headers, cookie } = payload;
    if (typeof target !== 'string' || !isDouyinUrl(target)) {
      throw new HttpError(400, 'url must be an https URL on a douyin.com host');
    }
    if (method != null && typeof method !== 'string') {
      throw new HttpError(400, 'method must be a string');
    }
    if (body != null && typeof body !== 'string') {
      throw new HttpError(400, 'body must be a string or null');
    }
    if (body_b64 != null && (typeof body_b64 !== 'string' || !BASE64_RE.test(body_b64))) {
      throw new HttpError(400, 'body_b64 must be base64 text or null');
    }
    if (body != null && body_b64 != null) {
      throw new HttpError(400, 'pass either body or body_b64, not both');
    }
    if (headers != null && (typeof headers !== 'object' || Array.isArray(headers))) {
      throw new HttpError(400, 'headers must be an object');
    }
    if (cookie != null && typeof cookie !== 'string') {
      throw new HttpError(400, 'cookie must be a string');
    }
    sendJson(res, 200, signer.sign({ url: target, method, body, body_b64, headers, cookie }));
    return;
  }

  if (url.pathname === '/passport/check_qrconnect') {
    const { fp, token, next } = payload;
    requireString(fp, 'fp');
    requireString(token, 'token');
    requireString(next, 'next', { optional: true });
    sendJson(res, 200, buildCheckQrconnect({ fp, token, next }, signer));
    return;
  }

  if (url.pathname === '/passport/identity_token') {
    const { cookie, timestamp } = payload;
    requireString(cookie, 'cookie', { optional: true });
    requireTimestamp(timestamp);
    sendJson(res, 200, buildIdentityToken({ cookie, timestamp }, signer));
    return;
  }

  if (url.pathname === '/passport/password_login') {
    const { account, password, fp, cookie } = payload;
    requireString(account, 'account');
    requireString(password, 'password');
    requireString(fp, 'fp');
    requireString(cookie, 'cookie', { optional: true });
    sendJson(res, 200, buildPasswordLogin({ account, password, fp, cookie }, signer));
    return;
  }

  if (url.pathname === '/im/send') {
    const { fp, body_b64, cookie, timestamp } = payload;
    requireString(fp, 'fp');
    requireString(body_b64, 'body_b64');
    if (!BASE64_RE.test(body_b64)) {
      throw new HttpError(400, 'body_b64 must be base64 text');
    }
    requireString(cookie, 'cookie', { optional: true });
    requireTimestamp(timestamp);
    sendJson(res, 200, buildImSend({ fp, body_b64, cookie, timestamp }, signer));
    return;
  }

  if (url.pathname === '/im/report') {
    const {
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
    } = payload;
    requireString(base, 'base', { optional: true });
    requireString(fp, 'fp');
    requireString(uid, 'uid');
    requireString(conversation_id, 'conversation_id');
    requireString(conversation_short_id, 'conversation_short_id');
    requireString(client_message_id, 'client_message_id');
    requireString(content, 'content');
    requireString(access_key, 'access_key', { optional: true });
    requireString(cookie, 'cookie', { optional: true });
    if (!Number.isInteger(message_type) || message_type <= 0) {
      throw new HttpError(400, 'message_type must be a positive integer');
    }
    if (action_time_ms != null && (!Number.isInteger(action_time_ms) || action_time_ms <= 0)) {
      throw new HttpError(400, 'action_time_ms must be a positive integer');
    }
    sendJson(
      res,
      200,
      buildImReport(
        {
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
        },
        signer,
      ),
    );
    return;
  }

  sendJson(res, 404, { error: 'not found' });
}

const server = http.createServer((req, res) => {
  route(req, res).catch((err) => {
    const status = err instanceof HttpError ? err.status : 500;
    sendJson(res, status, { error: String((err && err.message) || err) });
  });
});

// A few bdms code paths schedule work that throws asynchronously; do not let
// that take down the service.
PROC.on('uncaughtException', (err) => {
  console.error('[signer] uncaughtException:', err && err.stack ? err.stack : err);
});
PROC.on('unhandledRejection', (err) => {
  console.error('[signer] unhandledRejection:', err && err.stack ? err.stack : err);
});

server.listen(PORT, HOST, () => {
  console.log(`[signer] listening on http://${HOST}:${PORT} bdms=${signer.version}`);
});
