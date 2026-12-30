import fs from 'node:fs'
import path from 'node:path'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { parse } from 'yaml'
import { defineConfig } from 'vite'

// All settings live in backend/config.yml, the one configuration file shared
// with the backend and the signer. Environment variables and .env files are not
// used. Only the `frontend` section is read here.
const CONFIG_PATH = path.resolve(import.meta.dirname, '../backend/config.yml')
const DEFAULT_PROXY_TARGET = 'http://127.0.0.1:8787'

interface FrontendSettings {
  apiBaseUrl: string
  proxyTarget: string
  douyinSmsMobile: string
}

function loadFrontendSettings(): FrontendSettings {
  const raw = fs.existsSync(CONFIG_PATH) ? fs.readFileSync(CONFIG_PATH, 'utf8') : ''
  const doc = (raw.trim() ? parse(raw) : null) as Record<string, unknown> | null
  const section = (doc?.frontend ?? {}) as {
    api_base_url?: unknown
    proxy_target?: unknown
    douyin_sms_mobile?: unknown
  }
  const text = (value: unknown) => (typeof value === 'string' ? value.trim() : '')
  return {
    apiBaseUrl: text(section.api_base_url),
    proxyTarget: text(section.proxy_target) || DEFAULT_PROXY_TARGET,
    douyinSmsMobile: text(section.douyin_sms_mobile),
  }
}

// https://vite.dev/config/
export default defineConfig(() => {
  const settings = loadFrontendSettings()
  const proxy = {
    '/api': {
      target: settings.proxyTarget,
      changeOrigin: true,
    },
  }
  return {
    plugins: [react(), tailwindcss()],
    resolve: {
      alias: {
        '@': path.resolve(import.meta.dirname, './src'),
      },
    },
    // Baked into the bundle; `frontend.api_base_url` empty means same-origin `/api`.
    define: {
      __API_BASE_URL__: JSON.stringify(settings.apiBaseUrl),
      // Optional prefill for the SMS sign-in phone field; empty leaves it blank.
      __DOUYIN_SMS_MOBILE__: JSON.stringify(settings.douyinSmsMobile),
    },
    server: { proxy },
    preview: { proxy },
  }
})
