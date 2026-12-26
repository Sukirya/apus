import { Text, onCleanup, signal } from '@apus/runtime';
import { RichContent, markdownStream } from '@apus/chat';
import type { Artifact } from '@apus/chat';

export default function Extension() {
  const append = markdownStream();
  const chunks = signal(append('<b>literal</b>\nName|Value\n---|---\n' + 'row|1\n'.repeat(31)));
  const preview = signal<Artifact[]>([{kind:'artifact', id:'preview', mimeType:'text/html', source:'<p>source</p>'}]);
  let released = 0;
  Object.assign(globalThis, {
    replacePreview() {
      chunks.set(append('new|2'));
      preview.set([{...preview()[0], mimeType:'text/plain', source:'updated'}]);
    },
    closePreview() { preview.set([]); },
    checkCleanup() { if (released !== 1) throw Error('preview cleanup count ' + released); },
  });
  return RichContent({
    get blocks() { return [...chunks(), ...preview()]; },
    renderArtifact(block) {
      if (block.mimeType !== 'text/plain') return undefined;
      onCleanup(() => released++);
      return Text({children:'preview ' + block.source});
    },
  });
}
