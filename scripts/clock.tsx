import { signal, Text, View } from '@apus/runtime';

export default function Clock() {
  const status = signal('start ' + performance.now());
  const lit = signal(false);
  setTimeout(() => status.set('ready ' + performance.now()), 0);
  const interval = setInterval(() => {
    status.set('tick ' + performance.now());
    if (performance.now() >= 40) clearInterval(interval);
  }, 20);
  setTimeout(() => {
    lit.set(true);
    setTimeout(() => status.set('nested ' + performance.now()), 5);
  }, 50);
  return View({ children: [
    View({ get style() { return { height: 32, background: lit() ? '#c80000' : '#000000', transition: '100ms linear' }; } }),
    View({ onClick: () => {
      function loop() { setTimeout(loop, 0); }
      loop();
    }, children: Text({ children: 'Loop' }) }),
    Text({ get children() { return status(); } }),
  ] });
}
