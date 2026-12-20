export default function HelloChat() {
  return (
    <view id="root" style="padding: 24px; gap: 16px; align-items: center">
      <view
        id="card"
        style="padding: 20px; gap: 10px; background: #ffffff; border-radius: 16px; width: 320px"
      >
        <text id="title" style="font-size: 24px; color: #111827">Apus Chat</text>
        <text id="message" style="font-size: 16px; color: #374151">
          Hello from the headless software renderer!
        </text>
      </view>
    </view>
  );
}
