import test from 'node:test';
import assert from 'node:assert/strict';
import { smoke } from './smoke.mjs';

const serial = 'emulator-5554';
const probe = {
  'get-state': 'device',
  'shell getprop ro.build.version.sdk': '35',
  'shell getprop ro.product.cpu.abilist': 'x86_64,x86',
  'shell getprop sys.boot_completed': '1',
  'shell pm list packages -u dev.apus.smoke': '',
};
const instrument = 'shell am instrument -w dev.apus.smoke/dev.apus.Smoke';
const cleanup = 'uninstall dev.apus.smoke';
function mock(overrides = {}) {
  const calls = [];
  const replies = { ...probe, install: 'Success', [cleanup]: 'Success',
    [instrument]: 'INSTRUMENTATION_RESULT: apus=passed\r\nINSTRUMENTATION_CODE: -1', ...overrides };
  function adb(selector, id, ...args) {
    assert.deepEqual([selector, id], ['-s', serial]);
    const command = args[0] === 'install' ? 'install' : args.join(' ');
    if (command === 'install') {
      assert.equal(args[1], '-R');
      assert.ok(args[2].replaceAll('\\', '/').endsWith('/target/smoke-x86_64/apus-debug.apk'));
    }
    calls.push(command);
    assert.ok(Object.hasOwn(replies, command));
    return replies[command];
  }
  return { calls, run: install => smoke(adb, serial, 'x86_64', install) };
}

test('probe is read only', () => {
  const device = mock();
  device.run(false);
  assert.deepEqual(device.calls, Object.keys(probe));
});

test('reject unavailable, incompatible, booting and occupied devices before install', () => {
  for (const [index, value] of ['offline', '20', 'arm64-v8a', '0', 'package:dev.apus.smoke'].entries()) {
    const device = mock({ [Object.keys(probe)[index]]: value });
    assert.throws(() => device.run(true));
    assert.deepEqual(device.calls, Object.keys(probe).slice(0, index + 1));
  }
});

test('failed install never uninstalls', () => {
  const device = mock({ install: 'Failure' });
  assert.throws(() => device.run(true), /Installation failed/);
  assert.equal(device.calls.at(-1), 'install');
});

test('require instrumentation result and status, clean up on either outcome', () => {
  for (const result of ['INSTRUMENTATION_CODE: -1', 'INSTRUMENTATION_RESULT: apus=passed\nINSTRUMENTATION_CODE: 0']) {
    const device = mock({ [instrument]: result });
    assert.throws(() => device.run(true), /Smoke failed/);
    assert.equal(device.calls.at(-1), cleanup);
  }
  const device = mock();
  device.run(true);
  assert.deepEqual(device.calls.slice(-3), ['install', instrument, cleanup]);
});
