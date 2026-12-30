'use strict';

// Playwright login worker for douyin-fire.
//
// The Rust backend starts this process once and talks to it over a local HTTP
// API. The worker drives a real local Chrome/Edge through playwright-core:
//   POST /session         open the Douyin home page in a visible browser
//   GET  /session         poll the login state; returns the session cookies
//   DELETE /session       close the browser and forget the session
//   POST /shutdown        stop the worker (closes any open browser)
//   GET  /healthz         liveness + browser availability
//
// Only the Cookie names/values and cookie domain metadata are reported back.
// Nothing is written to disk by the worker itself; the backend persists the
// imported session in `douyin_sessions` and protocol IM sending continues to
// use that stored session.

const http = require('node:http');
const fs = require('node:fs');

const { playwright: settings } = require('./config');

const HOST = settings.host;
const PORT = settings.port;
const TOKEN = settings.token;
const MAX_BODY = 16 * 1024;

let chromium = null;
let playwrightError = null;
try {
  // playwright-core is a normal dependency installed by `npm install`.
  chromium = require('playwright-core').chromium;
} catch (err) {
  playwrightError = err.message;
}

class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': Buffer.byteLength(body),
    'cache-control': 'no-store',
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
  return req.headers['x-playwright-token'] === TOKEN;
}

function log(...args) {
  console.log(`[playwright-worker] ${new Date().toISOString()}`, ...args);
}

/**
 * Candidate Chromium-based browsers on this machine. `playwright.executable`
 * in config.yml wins when set; otherwise the worker uses the system Chrome or
 * Edge (the Douyin login page is only ever driven in a visible window).
 */
function browserCandidates(configured) {
  const list = [];
  if (configured) list.push(configured);
  if (process.platform === 'win32') {
    const roots = [
      process.env['PROGRAMFILES'] || 'C:\\Program Files',
      process.env['PROGRAMFILES(X86)'] || 'C:\\Program Files (x86)',
      process.env.LOCALAPPDATA || '',
    ].filter(Boolean);
    for (const root of roots) {
      list.push(`${root}\\Google\\Chrome\\Application\\chrome.exe`);
      list.push(`${root}\\Microsoft\\Edge\\Application\\msedge.exe`);
    }
  } else if (process.platform === 'darwin') {
    list.push('/Applications/Google Chrome.app/Contents/MacOS/Google Chrome');
    list.push('/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge');
    list.push('/Applications/Chromium.app/Contents/MacOS/Chromium');
  } else {
    list.push('/usr/bin/google-chrome');
    list.push('/usr/bin/google-chrome-stable');
    list.push('/usr/bin/chromium');
    list.push('/usr/bin/chromium-browser');
    list.push('/usr/bin/microsoft-edge');
  }
  return list;
}

function findBrowser(configured) {
  for (const candidate of browserCandidates(configured)) {
    try {
      if (candidate && fs.existsSync(candidate)) return candidate;
    } catch {
      // ignore unreadable candidates
    }
  }
  return null;
}

/** Per-session browser options sent by the backend (admin runtime settings). */
function normalizeOptions(raw) {
  const o = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {};
  const executable = typeof o.executable === 'string' ? o.executable.trim() : '';
  const headless = typeof o.headless === 'boolean' ? o.headless : settings.headless;
  let timeoutMinutes = Number.isInteger(o.timeoutMinutes)
    ? o.timeoutMinutes
    : settings.timeoutMinutes;
  if (timeoutMinutes < 1) timeoutMinutes = 1;
  if (timeoutMinutes > 60) timeoutMinutes = 60;
  return {
    executable: executable || settings.executable,
    headless,
    timeoutMinutes,
  };
}

const DOUYIN_LOGIN_URL = 'https://www.douyin.com/';

/** Cookies that only appear once Douyin has actually signed the user in. */
const LOGIN_COOKIE_NAMES = ['sessionid', 'sessionid_ss'];

/**
 * Cookie metadata reported alongside the stored cookies. The leading dot is
 * kept so the backend can tell a `.douyin.com` domain cookie from a host-only
 * `www.douyin.com` cookie.
 */
function cookieDomainOf(cookie) {
  const raw = String(cookie.domain || 'www.douyin.com').trim().toLowerCase();
  return raw || 'www.douyin.com';
}

/**
 * A single active login session. Only one browser window is driven at a time;
 * a second `start` replaces the previous session.
 */
class LoginSession {
  constructor(options, startedAt) {
    this.options = options;
    this.startedAt = startedAt;
    this.context = null;
    this.page = null;
    this.status = 'starting'; // starting | waiting | done | error | cancelled | timeout
    this.description = '';
    this.finishedAt = null;
    this.cookies = [];
    this.cookieDomains = {};
    this.account = null;
    this.cookieImported = false;
    this.closed = false;
    this.timer = null;
    this.launching = null;
  }

  isActive() {
    return !this.closed && ['starting', 'waiting'].includes(this.status);
  }

  async start() {
    const executablePath = findBrowser(this.options.executable);
    if (!executablePath) {
      this.status = 'error';
      this.description = '未找到本机 Chrome 或 Edge 浏览器，请安装后在管理后台填写浏览器路径';
      this.finishedAt = Date.now();
      return;
    }
    const userDataDir = settings.profileDir;
    fs.mkdirSync(userDataDir, { recursive: true });
    const launchOptions = {
      executablePath,
      headless: this.options.headless,
      locale: 'zh-CN',
      viewport: this.options.headless ? { width: 1280, height: 860 } : null,
      args: [
        '--disable-blink-features=AutomationControlled',
        '--window-size=1280,900',
      ],
    };
    this.launching = chromium.launchPersistentContext(userDataDir, launchOptions);
    let context;
    try {
      context = await this.launching;
    } catch (err) {
      this.status = 'error';
      this.description = `浏览器启动失败：${err.message}`;
      this.finishedAt = Date.now();
      return;
    }
    if (this.closed) {
      // Cancelled while the browser was launching.
      await context.close().catch(() => {});
      return;
    }
    this.context = context;
    const pages = context.pages();
    this.page = pages[0] || (await context.newPage());
    this.page.on('close', () => {
      if (this.isActive()) {
        // User closed the window: stop waiting; keep whatever cookies exist.
        this.status = 'cancelled';
        this.description = '浏览器窗口已关闭';
        this.finishedAt = Date.now();
        this.clearTimer();
      }
    });
    this.status = 'waiting';
    this.description = '请在打开的浏览器窗口中完成抖音登录（扫码或验证码）';
    log(`session started (browser=${executablePath})`);

    const deadline = this.startedAt + this.options.timeoutMinutes * 60_000;
    this.timer = setInterval(() => {
      this.poll().catch((err) => log('poll error:', err.message));
      if (Date.now() > deadline && this.isActive()) {
        this.status = 'timeout';
        this.description = '登录超时，请重新开始';
        this.finishedAt = Date.now();
        this.clearTimer();
      }
    }, 1000);

    try {
      await this.page.goto(DOUYIN_LOGIN_URL, {
        waitUntil: 'domcontentloaded',
        timeout: 60_000,
      });
    } catch (err) {
      if (this.isActive()) {
        this.description = `打开抖音页面失败：${err.message}`;
      }
    }
    // Check right away in case the persistent profile was already signed in.
    await this.poll().catch(() => {});
  }

  clearTimer() {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  async poll() {
    if (!this.isActive() || !this.context) return;
    if (this.page && this.page.isClosed()) return;
    const cookies = await this.context.cookies(['https://www.douyin.com/', 'https://douyin.com/']);
    const names = new Set(cookies.map((c) => c.name));
    if (!LOGIN_COOKIE_NAMES.some((name) => names.has(name))) return;

    // Signed in. Keep only cookies that belong to douyin.com hosts (or the
    // session cookies Douyin itself sets) and report them with their domains.
    const kept = cookies.filter((c) => {
      const domain = cookieDomainOf(c).replace(/^\./, '');
      return domain === 'douyin.com' || domain.endsWith('.douyin.com');
    });
    this.cookies = kept.map((c) => ({ name: c.name, value: c.value }));
    this.cookieDomains = {};
    for (const c of kept) {
      // First occurrence wins: host-specific cookies are preferred over a
      // broader domain cookie with the same name.
      if (!(c.name in this.cookieDomains)) this.cookieDomains[c.name] = cookieDomainOf(c);
    }
    this.account = await this.readAccount();
    this.status = 'done';
    this.description = '';
    this.finishedAt = Date.now();
    this.clearTimer();
    log(`session signed in cookies=${kept.length}`);
  }

  /**
   * Best-effort account display info read from the signed-in page. The backend
   * always resolves the authoritative nickname / Douyin ID via its own
   * profile calls; this is only a convenience preview.
   */
  async readAccount() {
    try {
      if (!this.page || this.page.isClosed()) return null;
      const info = await this.page.evaluate(() => {
        const pick = (text) => (typeof text === 'string' && text.trim() ? text.trim() : null);
        const title = pick(document.title);
        const bodyText = document.body ? document.body.innerText.slice(0, 4000) : '';
        return { title, hasLoginForm: /扫码登录|验证码登录|密码登录/.test(bodyText) };
      });
      if (!info || info.hasLoginForm) return null;
      return { title: info.title };
    } catch {
      return null;
    }
  }

  snapshot() {
    return {
      status: this.status,
      description: this.description,
      startedAt: this.startedAt,
      finishedAt: this.finishedAt,
      cookies: this.status === 'done' ? this.cookies : [],
      cookieDomains: this.status === 'done' ? this.cookieDomains : {},
      account: this.account,
    };
  }

  async stop(status = 'cancelled', description = '') {
    this.clearTimer();
    if (this.isActive()) {
      this.status = status;
      if (description) this.description = description;
      this.finishedAt = Date.now();
    }
    this.closed = true;
    const context = this.context;
    this.context = null;
    this.page = null;
    if (context) {
      await context.close().catch(() => {});
    } else if (this.launching) {
      // Browser still launching; close it when it resolves.
      this.launching.then((ctx) => ctx.close()).catch(() => {});
    }
  }
}

let current = null;
let lastStartedAt = 0;

async function ensureSession() {
  if (!chromium) {
    throw new HttpError(503, `playwright-core 不可用：${playwrightError || '未安装依赖'}`);
  }
  if (current && current.isActive()) return current;
  return null;
}

async function route(req, res) {
  const url = new URL(req.url, 'http://localhost');

  if (req.method === 'GET' && url.pathname === '/healthz') {
    const override = (url.searchParams.get('executable') || '').trim();
    sendJson(res, 200, {
      ok: true,
      service: 'douyin-fire-playwright',
      playwright: Boolean(chromium),
      browser: findBrowser(override || settings.executable) || '',
      error: playwrightError || '',
    });
    return;
  }

  if (!authorized(req)) {
    sendJson(res, 401, { error: 'unauthorized' });
    return;
  }

  if (req.method === 'GET' && url.pathname === '/session') {
    if (!current) {
      sendJson(res, 404, { error: '没有进行中的浏览器登录' });
      return;
    }
    const snapshot = current.snapshot();
    sendJson(res, 200, snapshot);
    return;
  }

  if (req.method === 'POST' && url.pathname === '/session') {
    const body = await readJson(req);
    const options = normalizeOptions(body.options);
    if (!chromium) {
      throw new HttpError(503, `playwright-core 不可用：${playwrightError || '未安装依赖'}`);
    }
    // Replace any previous session/browser.
    if (current) {
      await current.stop('cancelled', '已被新的登录会话替换');
      current = null;
    }
    // Monotonic start timestamp: the backend uses it to tell whose browser
    // session is currently open on the shared worker.
    const startedAt = Math.max(Date.now(), lastStartedAt + 1);
    lastStartedAt = startedAt;
    const session = new LoginSession(options, startedAt);
    current = session;
    session.start().catch((err) => {
      log('session start failed:', err && err.stack ? err.stack : err);
      if (session.isActive()) {
        session.status = 'error';
        session.description = `浏览器登录失败：${err.message}`;
        session.finishedAt = Date.now();
        session.clearTimer();
      }
    });
    // Wait briefly so a browser launch failure is reported on the first call
    // instead of surfacing only on the next poll.
    const until = Date.now() + 1500;
    while (session.status === 'starting' && Date.now() < until) {
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    sendJson(res, 200, session.snapshot());
    return;
  }

  if (req.method === 'DELETE' && url.pathname === '/session') {
    const raw = url.searchParams.get('startedAt');
    const expected = raw == null || raw === '' ? null : Number(raw);
    if (expected !== null && !Number.isFinite(expected)) {
      throw new HttpError(400, 'startedAt must be a number');
    }
    if (current && (expected === null || current.startedAt === expected)) {
      await current.stop('cancelled', '已取消浏览器登录');
    }
    sendJson(res, 200, { ok: true });
    return;
  }

  if (req.method === 'POST' && url.pathname === '/shutdown') {
    if (current) await current.stop('cancelled', '服务已停止');
    sendJson(res, 200, { ok: true });
    // Stop accepting new work after the response has been flushed.
    setImmediate(() => {
      server.close(() => process.exit(0));
      setTimeout(() => process.exit(0), 1500).unref();
    });
    return;
  }

  sendJson(res, 404, { error: 'not found' });
}

const server = http.createServer((req, res) => {
  route(req, res).catch((err) => {
    const status = err instanceof HttpError ? err.status : 500;
    if (status >= 500) log('request failed:', err && err.stack ? err.stack : err);
    if (!res.headersSent) sendJson(res, status, { error: String((err && err.message) || err) });
    else res.end();
  });
});

server.listen(PORT, HOST, () => {
  log(`listening on http://${HOST}:${PORT} playwright=${Boolean(chromium)}`);
});

process.on('uncaughtException', (err) => {
  log('uncaughtException:', err && err.stack ? err.stack : err);
});
process.on('unhandledRejection', (err) => {
  log('unhandledRejection:', err && err.stack ? err.stack : err);
});
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, async () => {
    if (current) await current.stop('cancelled', '服务已停止').catch(() => {});
    server.close(() => process.exit(0));
    setTimeout(() => process.exit(0), 1000).unref();
  });
}
