export default function Showcase() {
  return (
    <view id="root" style="padding: 16px; gap: 12px; background: #0f172a">
      <view
        id="header"
        style="flex-direction: row; align-items: center; justify-content: space-between; padding: 12px 16px; background: #1e293b; border-radius: 12px"
      >
        <text id="brand" style="font-size: 20px; color: #f8fafc">Apus Workspace</text>
        <view id="status-pill" style="padding: 6px 12px; background: #10b981; border-radius: 10px">
          <text id="status-text" style="font-size: 12px; color: #052e16">Vulkan 1.3</text>
        </view>
      </view>

      <view id="body" style="flex-direction: row; flex-grow: 1; gap: 12px">
        <view id="sidebar" style="width: 180px; flex-shrink: 0; padding: 14px; gap: 10px; background: #1e293b; border-radius: 12px">
          <text id="nav-title" style="font-size: 14px; color: #94a3b8">Sessions</text>
          <view id="nav-1" style="padding: 10px; background: #334155; border-radius: 8px">
            <text id="nav-1-t" style="font-size: 14px; color: #f8fafc">Vulkan Slice</text>
          </view>
          <view id="nav-2" style="padding: 10px; background: #0f172a; border-radius: 8px">
            <text id="nav-2-t" style="font-size: 14px; color: #cbd5e1">Runtime Core</text>
          </view>
          <view id="nav-3" style="padding: 10px; background: #0f172a; border-radius: 8px">
            <text id="nav-3-t" style="font-size: 14px; color: #cbd5e1">TSX Compiler</text>
          </view>
        </view>

        <view id="main" style="flex-grow: 1; gap: 12px">
          <view id="metrics" style="flex-direction: row; gap: 12px">
            <view id="m1" style="flex-grow: 1; padding: 14px; gap: 6px; background: #1e293b; border-radius: 12px">
              <text id="m1-k" style="font-size: 12px; color: #94a3b8">Idle CPU</text>
              <text id="m1-v" style="font-size: 20px; color: #38bdf8">0 frames</text>
            </view>
            <view id="m2" style="flex-grow: 1; padding: 14px; gap: 6px; background: #1e293b; border-radius: 12px">
              <text id="m2-k" style="font-size: 12px; color: #94a3b8">Pipeline</text>
              <text id="m2-v" style="font-size: 20px; color: #a78bfa">1 draw</text>
            </view>
            <view id="m3" style="flex-grow: 1; padding: 14px; gap: 6px; background: #1e293b; border-radius: 12px">
              <text id="m3-k" style="font-size: 12px; color: #94a3b8">Shaders</text>
              <text id="m3-v" style="font-size: 20px; color: #34d399">SPIR-V</text>
            </view>
          </view>

          <view id="chat" style="flex-grow: 1; padding: 16px; gap: 12px; background: #1e293b; border-radius: 12px">
            <view id="msg-user" style="padding: 12px 14px; background: #2563eb; border-radius: 12px">
              <text id="msg-user-t" style="font-size: 14px; color: #eff6ff">
                Resize this window to test live Vulkan swapchain rebuild and flex layout.
              </text>
            </view>
            <view id="msg-ai" style="padding: 12px 14px; background: #334155; border-radius: 12px">
              <text id="msg-ai-t" style="font-size: 14px; color: #f1f5f9">
                Pipeline is cached across resizes and UpdateWindow flushes WM_PAINT immediately.
              </text>
            </view>
          </view>

          <view id="composer" style="flex-direction: row; align-items: center; gap: 10px; padding: 10px 14px; background: #1e293b; border-radius: 12px">
            <view id="input-box" style="flex-grow: 1; padding: 8px 10px; background: #0f172a; border-radius: 8px">
              <text id="input-ph" style="font-size: 14px; color: #64748b">Type a message...</text>
            </view>
            <view id="send-btn" style="padding: 8px 16px; background: #3b82f6; border-radius: 8px">
              <text id="send-t" style="font-size: 14px; color: #ffffff">Send</text>
            </view>
          </view>
        </view>
      </view>
    </view>
  );
}
