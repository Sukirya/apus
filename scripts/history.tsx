import { signal, Text, View, VirtualFor } from '@apus/runtime';
import { markdownStream, RichContent } from '@apus/chat';

export default function History() {
  const history = signal(Array.from({ length: 10000 }, (_, i) => i));
  const append = markdownStream();
  const blocks = signal(append('Start'));
  let part = 0;
  return View({ children: [
    VirtualFor({
      get each() { return history(); }, key: id => id, measureItems: true, itemHeight: 32,
      viewportHeight: 240, style: { height: 240 }, scrollStick: 'bottom',
      children: item => item() === 9999
        ? RichContent({ get blocks() { return blocks(); } })
        : Text({ style: { height: 24 + (item() % 3) * 8 }, children: 'Message ' + item() }),
    }),
    View({ children: Text({ children: 'Stream' }), onClick: () => blocks.set(append('\n**Reply ' + ++part + '**')) }),
    View({ children: Text({ children: 'Prepend' }), onClick: () => history.update(rows => [
      ...Array.from({ length: 500 }, (_, i) => i - 500), ...rows,
    ]) }),
  ] });
}
