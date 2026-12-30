# vendor/bdms-1.0.1.19-fix.01.js

Vendored, **unmodified** copy of the official ByteDance web risk-control SDK
(`bdms`), fetched on 2026-12-23 from:

    https://lf-c-flwb.bytetos.com/obj/rc-client-security/web/stable/1.0.1.19-fix.01/bdms.js

- Version header inside the file: `V 1.0.1.19-fix.01`
- Size: 147,530 bytes
- SHA-256: `a0e46f84476d63a1fa57bdcb47223e0e545c6ce0c3dacdd2818180dfa087909e`

This is a minified, obfuscated client script owned by ByteDance; it is not
covered by this repository's license. It is loaded into Node as-is with a
small browser shim (`src/emulation/shim.js`) and driven through a fake
`XMLHttpRequest`.

When the site ships a new version, download the new `bdms.js` from the CDN,
replace this file, and re-run `npm test` and `npm run live-check`. If the
signature is rejected (`error_code=4031`), the version is the first thing to
check.
