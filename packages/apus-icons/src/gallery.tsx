import { View } from "@apus/runtime";
import { Search, Plus, Settings, Trash, Check, Folder, ArrowRight } from "@apus/icons";

export default function Gallery() {
  return (
    <View class="flex-row gap-2 bg-white">
      <Search size={32} color="#2563eb" class="opacity-80" />
      <Plus /><Settings /><Trash /><Check /><Folder /><ArrowRight />
    </View>
  );
}
