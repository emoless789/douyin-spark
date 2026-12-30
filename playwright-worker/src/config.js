'use strict';

// Settings come only from backend/config.yml, the one configuration file of the
// project (shared with the backend, the signer and the frontend). Environment
// variables are not read. Missing keys fall back to the defaults below.
//
// Loaded once at require time, so it must be required before any other module.

const fs = require('node:fs');
const path = require('node:path');
const YAML = require('yaml');

const CONFIG_PATH = path.resolve(__dirname, '..', '..', 'backend', 'config.yml');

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

function loadPlaywrightSettings(file) {
  const section = (readConfigFile(file).playwright || {});
  return Object.freeze({
    host: text(section.host) || '127.0.0.1',
    port: Number.isInteger(section.port) ? section.port : 8791,
    token: text(section.token),
    profileDir:
      text(section.profile_dir) ||
      path.resolve(__dirname, '..', '..', 'backend', 'data', 'playwright-profile'),
    headless: section.headless === true,
    executable: text(section.executable),
    timeoutMinutes:
      Number.isInteger(section.timeout_minutes) && section.timeout_minutes > 0
        ? section.timeout_minutes
        : 10,
  });
}

const playwright = loadPlaywrightSettings(CONFIG_PATH);

module.exports = { CONFIG_PATH, playwright };