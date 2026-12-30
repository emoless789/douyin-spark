'use strict';

// Settings come only from backend/config.yml, the one configuration file of the
// project (shared with the backend and the frontend). Environment variables are
// not read. Missing keys fall back to the defaults below.
//
// Loaded once at require time, so it must be required before the bdms shim
// hides the `process` global (see emulation/shim.js / http/server.js).

const fs = require('node:fs');
const path = require('node:path');
const YAML = require('yaml');

const CONFIG_PATH = path.resolve(__dirname, '..', '..', 'backend', 'config.yml');

const DEFAULT_UA =
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36';

function readConfigFile(file) {
  if (!fs.existsSync(file)) return {};
  const raw = fs.readFileSync(file, 'utf8');
  if (!raw.trim()) return {};
  const parsed = YAML.parse(raw);
  return parsed && typeof parsed === 'object' ? parsed : {};
}

function text(value) {
  return typeof value === 'string' ? value.trim() : '';
}

function loadSignerSettings(file) {
  const section = readConfigFile(file).signer || {};
  const guardKeyFile = text(section.guard_key_file);

  // The guard file may carry the browser's real UA. It is fingerprinted into
  // a_bogus and dtrait, so it wins over the built-in default when `ua` is unset.
  let ua = text(section.ua);
  if (!ua && guardKeyFile) {
    try {
      const guard = JSON.parse(fs.readFileSync(guardKeyFile, 'utf8'));
      if (typeof guard.ua === 'string' && guard.ua) ua = guard.ua;
    } catch (err) {
      console.error('[signer] failed to read guard config for ua:', err.message);
    }
  }

  return Object.freeze({
    url: (text(section.url) || 'http://127.0.0.1:8790').replace(/\/+$/, ''),
    host: text(section.host) || '127.0.0.1',
    port: Number.isInteger(section.port) ? section.port : 8790,
    token: text(section.token),
    guardKeyFile,
    ua: ua || DEFAULT_UA,
  });
}

const signer = loadSignerSettings(CONFIG_PATH);

module.exports = { CONFIG_PATH, signer };
