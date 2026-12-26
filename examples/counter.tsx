import { ScrollView, Text, View, batch, memo, signal } from "@apus/runtime";

interface ButtonProps {
  label: string;
  bg: string;
  onClick: () => void;
}

function Button({ label, bg, onClick }: ButtonProps) {
  return (
    <View
      class="px-4 py-2.5 rounded-[10px] items-center cursor-pointer"
      style={{ background: bg }}
      onClick={onClick}
    >
      <Text class="text-base text-white">{label}</Text>
    </View>
  );
}

const LOG_ENTRIES = [
  "01. Vulkan 1.3 dynamic_rendering 已激活",
  "02. 纯 Rust naga SPIR-V 着色器已加载",
  "03. QuickJS-NG @apus/runtime 响应式已挂载",
  "04. 真实系统字体（Segoe UI + 微软雅黑）抗锯齿渲染",
  "05. Flex 行/列布局 + 像素级裁剪已验证",
  "06. 滚动容器鼠标滚轮输入已就绪",
  "07. 绝对定位覆盖层支持动态切换",
  "08. 静止空闲 0 帧零 CPU 占用",
];

export default function Counter() {
  const count = signal(0);
  const showOverlay = signal(false);
  const doubled = memo(() => count() * 2);
  const status = memo(() =>
    count() === 0 ? "Idle" : count() > 0 ? "Positive" : "Negative"
  );

  return (
    <View class="p-5 gap-3.5 bg-[#0f172a]">
      <View class="flex-row items-center justify-between px-4 py-3 bg-[#1e293b] rounded-xl">
        <Text class="text-xl text-[#f8fafc]">Apus 原生 UI · Vertical Slice</Text>
        <View class="px-3 py-1.5 bg-[#10b981] rounded-[10px]">
          <Text class="text-xs text-[#052e16]">TSX + Vulkan</Text>
        </View>
      </View>

      <View class="flex-row gap-3">
        <View class="w-[160px] flex-1 p-3.5 gap-1.5 bg-[#1e293b] rounded-xl">
          <Text class="text-xs text-[#94a3b8]">Count</Text>
          <Text class="text-[28px] text-[#38bdf8]">{count()}</Text>
        </View>
        <View class="w-[180px] flex-1 p-3.5 gap-1.5 bg-[#1e293b] rounded-xl">
          <Text class="text-xs text-[#94a3b8]">Doubled</Text>
          <Text class="text-[28px] text-[#a78bfa]">{doubled()}</Text>
        </View>
        <View class="w-[180px] flex-1 p-3.5 gap-1.5 bg-[#1e293b] rounded-xl">
          <Text class="text-xs text-[#94a3b8]">Status</Text>
          <Text class="text-xl text-[#34d399]">{status()}</Text>
        </View>
      </View>

      <View class="flex-row gap-2.5 p-3.5 bg-[#1e293b] rounded-xl">
        <Button label="-1" bg="#475569" onClick={() => count.update((n) => n - 1)} />
        <Button label="+1" bg="#2563eb" onClick={() => count.update((n) => n + 1)} />
        <Button
          label="+10"
          bg="#7c3aed"
          onClick={() =>
            batch(() => {
              for (let i = 0; i < 10; i++) {
                count.update((n) => n + 1);
              }
            })
          }
        />
        <Button label="Reset" bg="#dc2626" onClick={() => count.set(0)} />
        <Button
          label="Overlay"
          bg="#0d9488"
          onClick={() => showOverlay.update((v) => !v)}
        />
      </View>

      <ScrollView class="h-[132px] p-3 gap-2 bg-[#1e293b] rounded-xl">
        {LOG_ENTRIES.map((line) => (
          <View class="px-3 py-2 bg-[#0f172a] rounded-lg">
            <Text class="text-sm text-[#cbd5e1]">{line}</Text>
          </View>
        ))}
      </ScrollView>

      <View
        class="absolute top-[76px] right-[28px] w-[290px] p-4 gap-2.5 bg-[#312e81] rounded-[14px]"
        style={showOverlay() ? undefined : { display: "none" }}
      >
        <Text class="text-base text-[#f8fafc]">Overlay Panel</Text>
        <Text class="text-sm text-[#c7d2fe]">
          Count is {count()} (x2 = {doubled()} ).
        </Text>
        <Button label="Close" bg="#4f46e5" onClick={() => showOverlay.set(false)} />
      </View>
    </View>
  );
}
