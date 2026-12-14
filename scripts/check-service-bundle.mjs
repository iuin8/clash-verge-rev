// Fail fast when a local build would package a stale generated service helper.
// `pnpm build` does not run `pnpm prebuild`; the ignored src-tauri/resources
// directory can therefore contain an old helper. The release workflow runs
// prebuild explicitly, but local builds need the same invariant.

import { readFileSync, readdirSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const cargoManifest = join(root, 'src-tauri', 'Cargo.toml')
const cargo = readFileSync(cargoManifest, 'utf8')
// The dependency may be declared with a release tag or with an inline
// version (service-release.mjs resolves the helper from that version). Prefer
// the explicit tag when present, otherwise fall back to the version field.
const dependency = cargo.match(
  /^clash_verge_service_ipc\s*=\s*\{[^}]*\b(?:tag\s*=\s*"v?([^"]+)"|version\s*=\s*"([^"]+)")/m,
)
const expected = dependency?.[1] || dependency?.[2]
if (!expected) {
  throw new Error(
    'clash_verge_service_ipc must declare a tagged or versioned service helper',
  )
}
const serviceName =
  process.platform === 'win32'
    ? 'clash-verge-service.exe'
    : 'clash-verge-service'
// Linux bundles the service helpers as externalBin sidecars with a target
// suffix; macOS and Windows keep the plain resources path.
const serviceDir =
  process.platform === 'linux'
    ? join(root, 'src-tauri', 'sidecar')
    : join(root, 'src-tauri', 'resources')
const servicePath =
  process.platform === 'linux'
    ? readdirSync(serviceDir)
        .filter(
          (name) =>
            name.startsWith('clash-verge-service-') &&
            !name.startsWith('clash-verge-service-install') &&
            !name.startsWith('clash-verge-service-uninstall'),
        )
        .map((name) => join(serviceDir, name))
        .sort()[0]
    : join(serviceDir, serviceName)

let bytes
try {
  if (!servicePath) throw new Error('not found')
  bytes = readFileSync(servicePath)
} catch {
  throw new Error(
    `missing generated service helper under ${serviceDir}; run "pnpm run prebuild" before building`,
  )
}
const marker = Buffer.from(expected, 'latin1')
if (!bytes.includes(marker)) {
  throw new Error(
    `stale generated service helper ${servicePath}: expected ${expected}; run "pnpm run prebuild" and rebuild`,
  )
}
console.log(`ok: service helper matches ${expected}`)
