import { Input, signal, Text, View } from "@apus/runtime";
import { Button } from "@apus/base/button";

export default function Composition() {
  const value = signal("initial");
  return (
    <View>
      <Button aria-label="Add"><Text>+</Text><Text>New</Text></Button>
      <Button aria-label="Clear" onPress={() => value.set("")}><Text>x</Text></Button>
      <View>
        <Text>$</Text>
        <Input value={value()} onInput={value.set} />
        <Text>USD</Text>
      </View>
    </View>
  );
}
