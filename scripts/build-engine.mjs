import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const crate = process.argv[2]
if (!['office', 'pdf', 'cad', 'raster', 'text'].includes(crate)) throw Error('请选择 office、pdf、cad、raster 或 text 引擎。')
function run(command, args) {
  const result = spawnSync(command, args, { cwd: root, stdio: 'inherit' })
  if (result.error) throw result.error
  if (result.status !== 0) process.exit(result.status ?? 1)
}
run('cargo', ['build', '--locked', '--manifest-path', `${crate}/Cargo.toml`, '--release', '--target', 'wasm32-unknown-unknown'])
run(process.env.WASM_BINDGEN || 'wasm-bindgen', [
  '--target', 'web', '--no-typescript', '--out-dir', 'lib/engine',
  `${crate}/target/wasm32-unknown-unknown/release/quireloft_${crate}.wasm`,
])
