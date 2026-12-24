'use strict';

// End-to-end check against the live Douyin endpoint through a running signer.
// The signer URL comes from `signer.url` in backend/config.yml:
//   node scripts/live-check.js
//
// It only creates an anonymous QR login session and polls its status ("new");
// no account or cookie is involved.

const https = require('node:https');
const { signer: settings } = require('../src/config');

const SIGNER = settings.url;
const QUERY = new URLSearchParams({
  passport_jssdk_version: '3.4.9',
  passport_jssdk_type: 'normal',
  is_from_ttaccountsdk: '1',
  aid: '6383',
  is_from_iesaccountsaas: '1',
  next: 'https://www.douyin.com',
}).toString();

function httpsJson({ method = 'GET', url, headers = {}, body = null }) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const req = https.request(
      { hostname: u.hostname, path: u.pathname + u.search, method, headers },
      (res) => {
        let text = '';
        res.setEncoding('utf8');
        res.on('data', (c) => (text += c));
        res.on('end', () => resolve({ status: res.statusCode, text }));
      },
    );
    req.on('error', reject);
    if (body != null) req.write(body);
    req.end();
  });
}

async function main() {
  const health = await (await fetch(`${SIGNER}/healthz`)).json();
  if (!health.ok) throw new Error(`signer unhealthy: ${JSON.stringify(health)}`);
  console.log(`signer ok: bdms=${health.bdms}`);

  const qr = await httpsJson({
    url: `https://www.douyin.com/passport/web/get_qrcode/?${QUERY}`,
    headers: { 'user-agent': health.ua, accept: 'application/json, text/plain, */*' },
  });
  const qrData = JSON.parse(qr.text).data || {};
  console.log(`get_qrcode: error_code=${qrData.error_code} has_token=${Boolean(qrData.token)}`);
  if (qrData.error_code !== 0) throw new Error(`get_qrcode failed: ${qr.text.slice(0, 200)}`);

  const fpResp = await (await fetch(`${SIGNER}/s_v_web_id`)).json();
  if (!fpResp.s_v_web_id) throw new Error(`s_v_web_id failed: ${JSON.stringify(fpResp)}`);
  console.log(`s_v_web_id: ${fpResp.s_v_web_id}`);

  const prepared = await (await fetch(`${SIGNER}/passport/check_qrconnect`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ fp: fpResp.s_v_web_id, token: qrData.token }),
  })).json();
  if (!prepared.url || !prepared.body) {
    throw new Error(`preparing check_qrconnect failed: ${JSON.stringify(prepared)}`);
  }

  const check = await httpsJson({
    method: 'POST',
    url: prepared.url,
    headers: {
      'user-agent': health.ua,
      accept: 'application/json, text/plain, */*',
      'content-type': 'application/x-www-form-urlencoded',
      'web-sdk-version': '1',
    },
    body: prepared.body,
  });
  const data = JSON.parse(check.text).data || {};
  console.log(`check_qrconnect: error_code=${data.error_code} status=${data.status}`);
  if (data.error_code !== 0) throw new Error(`check_qrconnect rejected: ${check.text.slice(0, 200)}`);
}

main().catch((err) => {
  console.error(err.message || err);
  process.exitCode = 1;
});
