import { Text, View, batch, memo, mount, signal } from "@apus/runtime";

const count = signal(0);
const doubled = memo(() => count() * 2);
const status = memo(() =>
  count() === 0 ? "Idle (click a button)" : count() > 0 ? "Positive" : "Negative"
);

function button(label, bg, onClick) {
  return View({
    style: `padding: 10px 18px; background: ${bg}; border-radius: 10px; align-items: center`,
    onClick,
    children: [Text({ style: "font-size: 16px; color: #ffffff", children: label })],
  });
}

mount(() =>
  View({
    style: "padding: 20px; gap: 16px; background: #0f172a",
    children: [
      View({
        style:
          "flex-direction: row; align-items: center; justify-content: space-between; padding: 12px 16px; background: #1e293b; border-radius: 12px",
        children: [
          Text({ style: "font-size: 20px; color: #f8fafc", children: "Apus Counter" }),
          View({
            style: "padding: 6px 12px; background: #10b981; border-radius: 10px",
            children: [Text({ style: "font-size: 12px; color: #052e16", children: "QuickJS + Vulkan" })],
          }),
        ],
      }),
      View({
        style: "flex-direction: row; gap: 12px",
        children: [
          View({
            style:
              "width: 160px; flex-grow: 1; padding: 16px; gap: 8px; background: #1e293b; border-radius: 12px",
            children: [
              Text({ style: "font-size: 12px; color: #94a3b8", children: "Count" }),
              Text({ style: "font-size: 28px; color: #38bdf8", get children() { return `${count()}`; } }),
            ],
          }),
          View({
            style:
              "width: 180px; flex-grow: 1; padding: 16px; gap: 8px; background: #1e293b; border-radius: 12px",
            children: [
              Text({ style: "font-size: 12px; color: #94a3b8", children: "Doubled (memo)" }),
              Text({ style: "font-size: 28px; color: #a78bfa", get children() { return `${doubled()}`; } }),
            ],
          }),
          View({
            style:
              "width: 220px; flex-grow: 1; padding: 16px; gap: 8px; background: #1e293b; border-radius: 12px",
            children: [
              Text({ style: "font-size: 12px; color: #94a3b8", children: "Status" }),
              Text({ style: "font-size: 16px; color: #34d399", get children() { return status(); } }),
            ],
          }),
        ],
      }),
      View({
        style:
          "flex-direction: row; gap: 12px; padding: 16px; background: #1e293b; border-radius: 12px",
        children: [
          button("-1", "#475569", () => count.update((n) => n - 1)),
          button("+1", "#2563eb", () => count.update((n) => n + 1)),
          button("+10 (batch)", "#7c3aed", () =>
            batch(() => {
              for (let i = 0; i < 10; i++) {
                count.update((n) => n + 1);
              }
            })
          ),
          button("Reset", "#dc2626", () => count.set(0)),
        ],
      }),
    ],
  })
);
