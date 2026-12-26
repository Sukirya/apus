import { Input, signal, Text, View } from '@apus/runtime';

export default function Editor() {
  const value = signal('');
  const edits = signal(0);
  const submitted = signal('');
  return <View>
    <Input class="h-10 bg-white text-black" data-testid="editor" value={value()}
      onInput={(text) => { value.set(text); edits.update(n => n + 1); }}
      onSubmit={(text) => submitted.set(text)} />
    <Text>{'Edits ' + edits() + '=' + value()}</Text>
    <Text>{'Sent=' + submitted()}</Text>
  </View>;
}
