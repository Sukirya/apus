import { Input, ScrollView, Text, View, signal } from "@apus/runtime";

export default function Demo() {
  const count = signal(0);
  return (
    <ScrollView class="p-5 gap-4 bg-[#101927]">
      <Text class="text-sm text-[#72dec1]">APUS   /   ANDROID</Text>
      <Text class="text-[32px] text-white">Pocket counter</Text>
      <View class="p-5 gap-4 rounded-xl bg-[#1e3045]">
        <Text class="text-[56px] text-white">{count()}</Text>
        <View class="items-center py-4 rounded-xl bg-[#72dec1]" onClick={() => count.update(n => n + 1)}>
          <Text class="text-lg text-[#101927]">Add one</Text>
        </View>
        <View class="items-center py-3" onClick={() => count.set(0)}>
          <Text class="text-base text-white">Reset</Text>
        </View>
      </View>
      <Text class="text-sm text-[#adc2d8]">Note</Text>
      <Input class="h-[52px] px-4 rounded-xl bg-white text-[#101927]" placeholder="Type here" />
    </ScrollView>
  );
}
