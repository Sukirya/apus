import { batch, memo, mount, signal, text, view } from "@apus/runtime";

const count = signal(0);
const doubled = memo(() => count() * 2);
const status = memo(() =>
  count() === 0 ? "Idle (click a button)" : count() > 0 ? "Positive" : "Negative"
);

function button(label, bg, onClick) {
  return view(
    {
      style: `padding: 10px 18px; background: ${bg}; border-radius: 10px; align-items: center`,
      onClick,
    },
    text(label, { style: "font-size: 16px; color: #ffffff" })
  );
}

mount(() =>
  view(
    { style: "padding: 20px; gap: 16px; background: #0f172a" },
    view(
      {
        style:
          "flex-direction: row; align-items: center; justify-content: space-between; padding: 12px 16px; background: #1e293b; border-radius: 12px",
      },
      text("Apus Counter", { style: "font-size: 20px; color: #f8fafc" }),
      view(
        { style: "padding: 6px 12px; background: #10b981; border-radius: 10px" },
        text("QuickJS + Vulkan", { style: "font-size: 12px; color: #052e16" })
      )
    ),
    view(
      { style: "flex-direction: row; gap: 12px" },
      view(
        {
          style:
            "width: 160px; flex-grow: 1; padding: 16px; gap: 8px; background: #1e293b; border-radius: 12px",
        },
        text("Count", { style: "font-size: 12px; color: #94a3b8" }),
        text(() => `${count()}`, { style: "font-size: 28px; color: #38bdf8" })
      ),
      view(
        {
          style:
            "width: 180px; flex-grow: 1; padding: 16px; gap: 8px; background: #1e293b; border-radius: 12px",
        },
        text("Doubled (memo)", { style: "font-size: 12px; color: #94a3b8" }),
        text(() => `${doubled()}`, { style: "font-size: 28px; color: #a78bfa" })
      ),
      view(
        {
          style:
            "width: 220px; flex-grow: 1; padding: 16px; gap: 8px; background: #1e293b; border-radius: 12px",
        },
        text("Status", { style: "font-size: 12px; color: #94a3b8" }),
        text(() => status(), { style: "font-size: 16px; color: #34d399" })
      )
    ),
    view(
      {
        style:
          "flex-direction: row; gap: 12px; padding: 16px; background: #1e293b; border-radius: 12px",
      },
      button("-1", "#475569", () => count.update((n) => n - 1)),
      button("+1", "#2563eb", () => count.update((n) => n + 1)),
      button("+10 (batch)", "#7c3aed", () =>
        batch(() => {
          for (let i = 0; i < 10; i++) {
            count.update((n) => n + 1);
          }
        })
      ),
      button("Reset", "#dc2626", () => count.set(0))
    )
  )
);
