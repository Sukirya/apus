((send) => {
  delete globalThis.__send;
  const calls = new Map();
  let sequence = 0;
  function reply(id, ok, value) {
    const call = calls.get(id);
    if (!call) return;
    calls.delete(id);
    if (ok) call.resolve(value);
    else call.reject(new Error(value));
  }
  Object.defineProperty(globalThis, '__reply', {value:reply});
  let listener;
  Object.defineProperty(globalThis, '__deliver', {value:(handler, payload) => listener?.(handler, payload)});
  globalThis.bridge = Object.freeze({
    onEvent(fn) { listener = fn; },
    request(token, body) {
      const id = ++sequence;
      if (id > 0xffffffff || !send(id, token, body, false)) throw new Error('Invalid request or quota exceeded');
      const promise = new Promise((resolve,reject) => calls.set(id, {resolve,reject}));
      return {promise, cancel() {
        if (send(id, '', '', true)) reply(id, false, 'Cancelled');
      }};
    },
  });
})(globalThis.__send);
