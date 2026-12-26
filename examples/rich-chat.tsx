import { View, Text, VirtualFor, signal } from '@apus/runtime';
import { markdownStream, RichContent } from '@apus/chat';

export default function Chat() {
  const append = markdownStream();
  const blocks = signal(append("**Assistant**  *reply*  |  `native`  [details](https://example.com)\n- [ ] Review response\n```ts\nconst count = "));
  setTimeout(() => blocks.set(append("42;\n```\nCost | Tokens\n---|---\nLow | 42\n\n$x^2 + \\frac{1}{2}$")), 20);
  return View({style:{padding:20,gap:12,background:'#ffffff'},children:[
    VirtualFor({each:Array.from({length:5000},(_,i)=>i),itemHeight:24,viewportHeight:96,measureItems:true,
      style:{height:96},scrollStick:'bottom',children:item=>Text({style:{height:24},get children(){return 'Message '+item();}})}),
    RichContent({get blocks(){return blocks();}}),
  ]});
}
