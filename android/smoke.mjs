import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const pkg = 'dev.apus.smoke';

export function smoke(adb, serial, abi, install) {
  if (!serial || !['arm64-v8a', 'x86_64'].includes(abi)) {
    throw Error('Usage: node android/smoke.mjs SERIAL arm64-v8a|x86_64 [--run]');
  }
  const device = (...args) => adb('-s', serial, ...args).trim();
  if (device('get-state') !== 'device') throw Error('Device offline or unauthorized');
  const prop = name => device('shell', 'getprop', name);
  const api = Number(prop('ro.build.version.sdk'));
  if (!Number.isInteger(api) || api < 21 || !prop('ro.product.cpu.abilist').split(',').includes(abi)) {
    throw Error('Need API 21+ and ' + abi);
  }
  if (prop('sys.boot_completed') !== '1') throw Error('Boot incomplete');
  const packages = device('shell', 'pm', 'list', 'packages', '-u', pkg);
  if (packages) throw Error('Smoke package present or package check failed: ' + packages);
  if (!install) return 'Device ready. No installation requested.';

  const apk = fileURLToPath(new URL('./target/smoke-' + abi + '/apus-debug.apk', import.meta.url));
  const status = device('install', '-R', apk);
  if (!/^Success$/m.test(status)) throw Error('Installation failed: ' + status);
  try {
    const result = device('shell', 'am', 'instrument', '-w', pkg + '/dev.apus.Smoke');
    if (!/^INSTRUMENTATION_RESULT: apus=passed$/m.test(result) || !/^INSTRUMENTATION_CODE: -1$/m.test(result)) {
      throw Error('Smoke failed: ' + result);
    }
    return 'Counter tap and pause/resume passed.';
  } finally {
    if (device('uninstall', pkg) !== 'Success') throw Error('Could not remove ' + pkg);
  }
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const [, , serial, abi, flag] = process.argv;
  if (process.argv.length > 5 || (flag && flag !== '--run')) throw Error('Unexpected arguments');
  const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', timeout: 60000 });
  console.log(smoke(adb, serial, abi, flag === '--run'));
}
