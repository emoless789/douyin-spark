'use strict';

// HTTP access log for the signer sidecar. The line layout matches the Rust
// backend's `[HTTP]` access log (backend/src/infrastructure/logging.rs):
//
//   [HTTP] 2026/12/24 - 10:27:07 | 200 |      1.514ms |       127.0.0.1 | GET     "/api/health"
//
// The sidecar appends the signature type it produced for the request; `/sign`
// also shows the upstream request that was signed:
//
//   [HTTP] 2026/12/25 - 20:30:12 | 200 |      3.412ms |       127.0.0.1 | POST    "/sign" | sign=bdms-a_bogus target=POST https://www.douyin.com/passport/web/check_qrconnect/

// Captured before the bdms shim hides the Node `process` global.
const PROC = process;

const RESET = '\x1b[0m';
const DIM = '\x1b[2m';
const RED = '\x1b[31m';
const GREEN = '\x1b[32m';
const YELLOW = '\x1b[33m';
const BLUE = '\x1b[34m';
const MAGENTA = '\x1b[35m';
const CYAN = '\x1b[36m';

function pad2(n) {
  return String(n).padStart(2, '0');
}

function formatTimestamp(date = new Date()) {
  return (
    `${date.getFullYear()}/${pad2(date.getMonth() + 1)}/${pad2(date.getDate())} - ` +
    `${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`
  );
}

// Human-readable duration, e.g. `820µs`, `1.514ms`, `2.031s` (same as Rust).
function formatDuration(micros) {
  if (micros >= 1_000_000) return `${(micros / 1_000_000).toFixed(3)}s`;
  if (micros >= 1_000) return `${(micros / 1_000).toFixed(3)}ms`;
  return `${micros}µs`;
}

// Status color by class, like Gin: 2xx green, 3xx cyan, 4xx yellow, 5xx red.
function statusColor(status) {
  if (status >= 200 && status <= 299) return GREEN;
  if (status >= 300 && status <= 399) return CYAN;
  if (status >= 400 && status <= 499) return YELLOW;
  return RED;
}

// Method color, like Gin.
function methodColor(method) {
  switch (method) {
    case 'GET':
      return BLUE;
    case 'POST':
    case 'OPTIONS':
      return CYAN;
    case 'PUT':
    case 'PATCH':
      return YELLOW;
    case 'DELETE':
      return RED;
    case 'HEAD':
      return MAGENTA;
    default:
      return RESET;
  }
}

/**
 * Renders one access-log line (without the trailing newline).
 *
 * @param {object} entry
 * @param {string} entry.method
 * @param {string} entry.path
 * @param {number} entry.status
 * @param {number} entry.latencyUs
 * @param {string} entry.ip
 * @param {string} [entry.sign]    signature type produced for the request
 * @param {string|null} [entry.target] upstream request signed by `/sign`
 * @param {boolean} [entry.ansi]
 * @param {Date} [entry.now]
 */
function formatHttpLog({
  method,
  path,
  status,
  latencyUs,
  ip,
  sign,
  target,
  ansi = false,
  now = new Date(),
}) {
  const paint = (code, text) => (ansi ? `${code}${text}${RESET}` : text);
  const verb = String(method || '-').toUpperCase();
  const signText = sign || '-';

  let out = '';
  out += paint(MAGENTA, '[HTTP]');
  out += ` ${formatTimestamp(now)} |`;
  out += paint(statusColor(Number(status)), ` ${String(status).padStart(3)} `);
  out += `| ${formatDuration(latencyUs).padStart(13)} | ${String(ip || '-').padStart(15)} | `;
  out += paint(methodColor(verb), verb.padEnd(7));
  out += ` ${JSON.stringify(String(path || '/'))}`;
  out += ` | sign=${paint(CYAN, signText)}`;
  if (target) out += ` target=${paint(DIM, target)}`;
  return out;
}

/** Peer address of the request, with IPv4-mapped IPv6 (`::ffff:`) stripped. */
function clientIp(req) {
  const addr = (req && req.socket && req.socket.remoteAddress) || '';
  if (!addr) return '-';
  return addr.startsWith('::ffff:') ? addr.slice(7) : addr;
}

function useColor() {
  return Boolean(PROC.stdout && PROC.stdout.isTTY) && !PROC.env.NO_COLOR;
}

/** Writes one access-log line to stdout. Colors only when stdout is a TTY. */
function logHttpAccess(entry) {
  const line = formatHttpLog({ ...entry, ansi: entry.ansi ?? useColor() });
  PROC.stdout.write(`${line}\n`);
}

module.exports = {
  formatHttpLog,
  formatDuration,
  formatTimestamp,
  clientIp,
  logHttpAccess,
};
