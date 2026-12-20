import { batch, memo, signal } from "@apus/runtime";

interface ButtonProps {
  label: string;
  bg: string;
  onClick: () => void;
}

function Button(props: ButtonProps) {
  return (
    <view
      style={`padding: 10px 16px; background: ${props.bg}; border-radius: 10px; align-items: center`}
      onClick={props.onClick}
    >
      <text style="font-size: 16px; color: #ffffff">{props.label}</text>
    </view>
  );
}

const LOG_ENTRIES = [
  "01. Vulkan 1.3 dynamic_rendering active",
  "02. Pure-Rust naga SPIR-V shader loaded",
  "03. QuickJS-NG @apus/runtime mounted",
  "04. Retained UiTree atomic batch ready",
  "05. Flex row + column + clip verified",
  "06. Scroll container mouse-wheel enabled",
  "07. Absolute overlay layer supported",
  "08. Idle mode emits 0 frames",
];

export default function Counter() {
  const count = signal(0);
  const showOverlay = signal(false);
  const doubled = memo(() => count() * 2);
  const status = memo(() =>
    count() === 0 ? "Idle" : count() > 0 ? "Positive" : "Negative"
  );

  return (
    <view style="padding: 20px; gap: 14px; background: #0f172a">
      <view style="flex-direction: row; align-items: center; justify-content: space-between; padding: 12px 16px; background: #1e293b; border-radius: 12px">
        <text style="font-size: 20px; color: #f8fafc">Apus Vertical Slice</text>
        <view style="padding: 6px 12px; background: #10b981; border-radius: 10px">
          <text style="font-size: 12px; color: #052e16">TSX + Vulkan</text>
        </view>
      </view>

      <view style="flex-direction: row; gap: 12px">
        <view style="width: 160px; flex-grow: 1; padding: 14px; gap: 6px; background: #1e293b; border-radius: 12px">
          <text style="font-size: 12px; color: #94a3b8">Count</text>
          <text style="font-size: 28px; color: #38bdf8">{count()}</text>
        </view>
        <view style="width: 180px; flex-grow: 1; padding: 14px; gap: 6px; background: #1e293b; border-radius: 12px">
          <text style="font-size: 12px; color: #94a3b8">Doubled</text>
          <text style="font-size: 28px; color: #a78bfa">{doubled()}</text>
        </view>
        <view style="width: 180px; flex-grow: 1; padding: 14px; gap: 6px; background: #1e293b; border-radius: 12px">
          <text style="font-size: 12px; color: #94a3b8">Status</text>
          <text style="font-size: 20px; color: #34d399">{status()}</text>
        </view>
      </view>

      <view style="flex-direction: row; gap: 10px; padding: 14px; background: #1e293b; border-radius: 12px">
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
      </view>

      <view style="overflow: scroll; height: 132px; padding: 12px; gap: 8px; background: #1e293b; border-radius: 12px">
        {LOG_ENTRIES.map((line) => (
          <view style="padding: 8px 12px; background: #0f172a; border-radius: 8px">
            <text style="font-size: 14px; color: #cbd5e1">{line}</text>
          </view>
        ))}
      </view>

      <view
        style={
          showOverlay()
            ? "display: flex; position: absolute; top: 76px; right: 28px; width: 290px; padding: 16px; gap: 10px; background: #312e81; border-radius: 14px"
            : "display: none; position: absolute; top: 76px; right: 28px; width: 290px"
        }
      >
        <text style="font-size: 16px; color: #f8fafc">Overlay Panel</text>
        <text style="font-size: 14px; color: #c7d2fe">
          Count is {count()} (x2 = {doubled()}).
        </text>
        <Button label="Close" bg="#4f46e5" onClick={() => showOverlay.set(false)} />
      </view>
    </view>
  );
}
