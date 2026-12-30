'use strict';

// Captured before ./shim hides the Node `process` global.
const PROC = process;

const fs = require('node:fs');
const path = require('node:path');
const { CHROME_UA, SCREEN, loadBdms } = require('./shim');
const { PureABogusSigner } = require('./abogus');

const VENDOR_FILE = path.join(__dirname, '..', '..', 'vendor', 'bdms-1.0.1.19-fix.01.js');

// URL path prefixes that bdms should sign. It matches against the pathname.
const SIGN_PATHS = [
  '^/passport/',
  '^/aweme/v1/',
  '^/aweme/v2/',
  '^/webcast/',
  '^/live/',
  '^/eapi/',
  '^/v1/message/',
  '^/captcha/',
  '^/ecom/',
  '^/luna/',
  '^/douplus/',
  '^/api/ad/',
];

function parseVersion(source) {
  const m = /^\/\*\s*V\s*([^\s*]+)/.exec(source);
  return m ? m[1] : 'unknown';
}

function extractABogus(url) {
  const m = /[?&]a_bogus=([^&]*)/.exec(url);
  return m ? decodeURIComponent(m[1]) : null;
}

// IM write endpoints are validated much more strictly by Douyin Argus.
// bdms in the Node shim emits environment-dependent header fields that
// fail there, so sign these with the pure implementation pinned to the
// values captured from the real headed chat page.
function usesPureABogus(url) {
  try {
    const parsed = new URL(url);
    return parsed.hostname === 'imapi.douyin.com' && parsed.pathname.startsWith('/v1/message/');
  } catch {
    return false;
  }
}

function createSigner({ vendorFile = VENDOR_FILE } = {}) {
  const source = fs.readFileSync(vendorFile, 'utf8');
  const version = parseVersion(source);
  const bdms = loadBdms(source, path.basename(vendorFile));

  // Live chat page initializes the IM bdms instance with this exact config
  // (captured from window.bdms.init): aid/pageId/ddrt/ic are required so the
  // a_bogus payload carries the same pageId 6241 / aid 6383 as the browser.
  bdms.init({
    aid: 6383,
    pageId: 6241,
    paths: SIGN_PATHS,
    boe: false,
    ddrt: 8.5,
    ic: 8.5,
  });

  /**
   * Sign a Douyin web request.
   *
   * @param {object} input
   * @param {string} input.url     absolute https URL on a douyin.com host
   * @param {string} [input.method] HTTP method (default GET)
   * @param {string|null} [input.body] raw request body as sent on the wire
   * @param {string|null} [input.body_b64] binary request body (protobuf etc.) as base64;
   *   when set, the exact bytes are handed to bdms as a Uint8Array
   * @param {Record<string,string>} [input.headers] headers sent with the request
   * @param {string} [input.cookie] Cookie header value visible to the signer
   * @returns {{url: string, a_bogus: string}}
   */
  function sign({ url, method = 'GET', body = null, body_b64 = null, headers = {}, cookie = '' }) {
    if (typeof url !== 'string' || !url) throw new TypeError('url must be a non-empty string');
    if (body != null && body_b64 != null) throw new TypeError('pass either body or body_b64, not both');
    if (usesPureABogus(url)) {
      const parsed = new URL(url);
      const pure = new PureABogusSigner({ fixed: false, ua: CHROME_UA });
      const aBogus = pure.signQuery(parsed.search.replace(/^\?/, ''), '', 'www.douyin.com');
      const sep = url.includes('?') ? '&' : '?';
      return { url: `${url}${sep}a_bogus=${encodeURIComponent(aBogus)}`, a_bogus: aBogus };
    }
    const prevCookie = globalThis.document.cookie;
    globalThis.document.cookie = cookie || '';
    try {
      const xhr = new globalThis.XMLHttpRequest();
      xhr.open(String(method || 'GET').toUpperCase(), url);
      for (const [name, value] of Object.entries(headers || {})) {
        if (value == null) continue;
        xhr.setRequestHeader(String(name), String(value));
      }
      if (body_b64 != null) xhr.send(Buffer.from(String(body_b64), 'base64'));
      else xhr.send(body == null ? null : String(body));

      const signedUrl = xhr._url || url;
      const aBogus = extractABogus(signedUrl);
      if (!aBogus) {
        throw new Error('bdms did not append a_bogus (path not covered by SIGN_PATHS?)');
      }
      return { url: signedUrl, a_bogus: aBogus };
    } finally {
      globalThis.document.cookie = prevCookie;
    }
  }

  return {
    sign,
    // Which a_bogus implementation `sign` uses for a URL: "pure" for IM
    // write endpoints, "bdms" for everything else.
    signMode: (url) => (usesPureABogus(url) ? 'pure' : 'bdms'),
    version,
    ua: CHROME_UA,
    screen: SCREEN,
    signPaths: SIGN_PATHS,
  };
}

module.exports = { createSigner, SIGN_PATHS, VENDOR_FILE };
