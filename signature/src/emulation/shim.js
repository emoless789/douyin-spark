'use strict';

// Minimal browser environment so the official bdms script (written for
// www.douyin.com) can run inside Node. Everything here is global state;
// loadBdms() installs it once per process.

const vm = require('node:vm');

// Must match the User-Agent that the Rust client sends on signed requests:
// bdms hashes navigator.userAgent into the signature. Set via `signer.ua` in
// backend/config.yml (see ../config.js).
const CHROME_UA = require('../config').signer.ua;

const SCREEN = { width: 1440, height: 900 };
const OUTER = { width: 1440, height: 990 };

function installGlobal(name, value) {
  Object.defineProperty(globalThis, name, {
    value,
    writable: true,
    configurable: true,
    enumerable: false,
  });
}

class FakeXHR {
  constructor() {
    this._url = '';
    this._method = 'GET';
    this._headers = {};
    this._body = null;
    this.readyState = 0;
    this.status = 0;
    this.responseText = '';
    this.response = '';
    this.onreadystatechange = null;
    this.onload = null;
    this.onerror = null;
    this.upload = {};
  }
  open(method, url) {
    this._method = String(method || 'GET').toUpperCase();
    this._url = String(url);
    this.readyState = 1;
  }
  setRequestHeader(name, value) {
    this._headers[String(name)] = String(value);
  }
  send(body) {
    this._body = body == null ? null : String(body);
    this.readyState = 4;
    this.status = 200;
    this.responseText = '{}';
    this.response = '{}';
    if (typeof this.onreadystatechange === 'function') this.onreadystatechange();
    if (typeof this.onload === 'function') this.onload();
  }
  addEventListener() {}
  removeEventListener() {}
  overrideMimeType() {}
  abort() {}
  getResponseHeader() {
    return null;
  }
  getAllResponseHeaders() {
    return '';
  }
}

function installShims() {
  installGlobal('window', globalThis);
  installGlobal('self', globalThis);

  globalThis.window = globalThis;
  globalThis.document = {
    [Symbol.toStringTag]: 'HTMLDocument',
    cookie: '',
    title: '',
    referrer: 'https://www.douyin.com/',
    URL: 'https://www.douyin.com/',
    charset: 'utf-8',
    readyState: 'complete',
    hidden: false,
    visibilityState: 'visible',
    createElement(tag) {
      return {
        tagName: String(tag || '').toUpperCase(),
        style: {},
        width: 0,
        height: 0,
        setAttribute() {},
        getAttribute() {
          return null;
        },
        appendChild() {},
        removeChild() {},
        addEventListener() {},
        removeEventListener() {},
        getContext() {
          return null;
        },
      };
    },
    addEventListener() {},
    removeEventListener() {},
    querySelector() {
      return null;
    },
    querySelectorAll() {
      return [];
    },
    getElementById() {
      return null;
    },
    documentElement: { style: {}, getAttribute: () => null },
    body: { style: {}, appendChild() {}, getAttribute: () => null },
    head: { appendChild() {} },
    createEvent() {
      return { initEvent() {} };
    },
  };

  installGlobal('navigator', {
    [Symbol.toStringTag]: 'Navigator',
    userAgent: CHROME_UA,
    appName: 'Netscape',
    appVersion: CHROME_UA.slice('Mozilla/'.length),
    platform: 'Win32',
    language: 'zh-CN',
    languages: ['zh-CN'],
    cookieEnabled: true,
    onLine: true,
    hardwareConcurrency: 24,
    deviceMemory: 16,
    maxTouchPoints: 10,
    vendor: 'Google Inc.',
    webdriver: false,
    sendBeacon: () => true,
    plugins: [
      { name: 'PDF Viewer' },
      { name: 'Chrome PDF Viewer' },
      { name: 'Chromium PDF Viewer' },
      { name: 'Microsoft Edge PDF Viewer' },
      { name: 'WebKit built-in PDF' },
    ],
    mimeTypes: [
      { type: 'application/pdf' },
      { type: 'text/pdf' },
    ],
    mediaDevices: { enumerateDevices: async () => [] },
    permissions: { query: async () => ({ state: 'prompt' }) },
  });

  installGlobal('location', {
    [Symbol.toStringTag]: 'Location',
    href: 'https://www.douyin.com/',
    origin: 'https://www.douyin.com',
    protocol: 'https:',
    host: 'www.douyin.com',
    hostname: 'www.douyin.com',
    pathname: '/',
    search: '',
    hash: '',
    port: '',
    assign() {},
    replace() {},
    reload() {},
  });

  // bdms fingerprints the window size and folds it into the a_bogus checksum.
  // These must be declared explicitly: a plain Node global has no innerWidth /
  // innerHeight / outerWidth / outerHeight and produces a short, mismatched
  // signature (168 chars instead of the browser's ~188).
  for (const [name, value] of [
    ['innerWidth', SCREEN.width],
    ['innerHeight', SCREEN.height],
    ['outerWidth', OUTER.width],
    ['outerHeight', OUTER.height],
  ]) {
    installGlobal(name, value);
  }

  installGlobal('screen', {
    [Symbol.toStringTag]: 'Screen',
    width: SCREEN.width,
    height: SCREEN.height,
    availWidth: SCREEN.width,
    availHeight: SCREEN.height,
    colorDepth: 24,
    pixelDepth: 24,
    orientation: { angle: 0, type: 'landscape-primary' },
  });

  // Intentionally does not implement Resource Timing: this shim only exists
  // for bdms's feature probes, and requests are made with node:http.
  // bdms reads performance.now() when building the a_bogus payload. Real
  // browsers return milliseconds since navigation start (small), NOT the
  // epoch timestamp — an epoch value is a strong bot signal.
  const perfStart = Date.now();
  const perfNow = () =>
    typeof globalThis.__perfNowOverride === 'number' ? globalThis.__perfNowOverride : Date.now() - perfStart;
  installGlobal('performance', {
    [Symbol.toStringTag]: 'Performance',
    now: perfNow,
    timeOrigin: perfStart,
    timing: { navigationStart: perfStart },
    getEntriesByType: () => [],
    getEntriesByName: () => [],
    mark() {},
    measure() {},
  });

  installGlobal('localStorage', {
    getItem: () => null,
    setItem() {},
    removeItem() {},
    clear() {},
    key: () => null,
  });
  installGlobal('sessionStorage', {
    getItem: () => null,
    setItem() {},
    removeItem() {},
    clear() {},
    key: () => null,
  });

  globalThis.addEventListener = () => {};
  globalThis.removeEventListener = () => {};
  globalThis.requestAnimationFrame = (cb) => setTimeout(() => cb(Date.now()), 16);
  globalThis.cancelAnimationFrame = (id) => clearTimeout(id);
  globalThis.matchMedia = () => ({
    matches: false,
    addListener() {},
    removeListener() {},
    addEventListener() {},
    removeEventListener() {},
  });
  globalThis.getComputedStyle = () => ({ getPropertyValue: () => '' });
  globalThis.MutationObserver = class {
    observe() {}
    disconnect() {}
    takeRecords() {
      return [];
    }
  };
  globalThis.IntersectionObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  globalThis.history = {
    [Symbol.toStringTag]: 'History',
    pushState() {},
    replaceState() {},
    state: null,
    length: 1,
  };
  globalThis.WebSocket = class {
    constructor() {}
    send() {}
    close() {}
    addEventListener() {}
  };
  globalThis.Notification = class {
    static requestPermission() {
      return Promise.resolve('denied');
    }
    static permission = 'denied';
  };
  globalThis.indexedDB = {
    open() {
      return { onsuccess: null, onerror: null, onupgradeneeded: null, result: null, error: null };
    },
  };
  globalThis.Event = class {
    constructor(type) {
      this.type = type;
    }
  };
  globalThis.CustomEvent = class extends globalThis.Event {};
  globalThis.Blob = class {
    constructor(parts, opts) {
      this.parts = parts;
      this.type = opts && opts.type;
    }
  };
  globalThis.FormData = class {
    append() {}
  };
  globalThis.Worker = class {};

  globalThis.XMLHttpRequest = FakeXHR;
  globalThis.Request = class {
    constructor(url) {
      this.url = url;
    }
  };
  globalThis.Headers = class {
    append() {}
    set() {}
    get() {
      return null;
    }
  };
  globalThis.fetch = async () => ({
    ok: true,
    status: 200,
    json: async () => ({}),
    text: async () => '',
  });
  globalThis.Image = class {
    set src(_v) {}
  };

  // bdms fingerprints the Error stack and treats Node frames as a red flag.
  const RealError = Error;
  function BrowserError(...args) {
    const err = new RealError(...args);
    Object.defineProperty(err, 'stack', {
      value: 'Error\n    at https://www.douyin.com/login_page:1:1',
      writable: true,
      configurable: true,
      enumerable: false,
    });
    return err;
  }
  BrowserError.prototype = RealError.prototype;
  BrowserError.captureStackTrace = undefined;
  BrowserError.prepareStackTrace = undefined;
  installGlobal('Error', BrowserError);
}

// bdms probes for Node-only globals (VM program 742). Hide them after the
// script is evaluated so its environment checksum looks like a browser.
function hideNodeGlobals() {
  for (const name of ['global', 'process']) {
    try {
      installGlobal(name, undefined);
    } catch {
      // ignore: nothing sensible to do if the runtime refuses
    }
  }
}

function loadBdms(source, filename = 'bdms.js') {
  installShims();
  vm.runInThisContext(source, { filename });
  hideNodeGlobals();
  const bdms = globalThis.window && globalThis.window.bdms;
  if (!bdms || typeof bdms.init !== 'function') {
    throw new Error('bdms script did not install window.bdms.init');
  }
  return bdms;
}

module.exports = { CHROME_UA, SCREEN, FakeXHR, loadBdms };
