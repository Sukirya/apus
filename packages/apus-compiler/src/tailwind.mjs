const SIDE_PROP = { t: "top", r: "right", b: "bottom", l: "left" };

const STATIC_UTILITIES = {};
function addStatic(prop, entries) {
  for (const [key, value] of Object.entries(entries)) {
    STATIC_UTILITIES[key] = [[prop, value]];
  }
}
function addRaw(entries) {
  for (const [key, value] of Object.entries(entries)) {
    STATIC_UTILITIES[key] = value;
  }
}

addStatic("display", { flex: "flex", grid: "grid", hidden: "none" });
addStatic("flex-direction", { "flex-row": "row", "flex-col": "column" });
addStatic("flex-wrap", { "flex-wrap": "wrap", "flex-nowrap": "nowrap" });
addRaw({
  "flex-1": [["flex-grow", "1"], ["flex-shrink", "1"]],
  "flex-none": [["flex-grow", "0"], ["flex-shrink", "0"]],
});
addStatic("flex-grow", { grow: "1", "grow-0": "0" });
addStatic("flex-shrink", { shrink: "1", "shrink-0": "0" });
addStatic("align-items", { "items-start": "start", "items-center": "center", "items-end": "end", "items-stretch": "stretch" });
addStatic("justify-content", {
  "justify-start": "start",
  "justify-center": "center",
  "justify-end": "end",
  "justify-between": "space-between",
});
addStatic("position", { relative: "relative", absolute: "absolute" });
addStatic("overflow", {
  "overflow-visible": "visible",
  "overflow-hidden": "hidden",
  "overflow-scroll": "scroll",
  "overflow-auto": "auto",
});
addStatic("font-weight", {
  "font-normal": "400",
  "font-medium": "500",
  "font-semibold": "600",
  "font-bold": "700",
});
addStatic("font-style", { italic: "italic", "not-italic": "normal" });
addStatic("text-overflow", { truncate: "ellipsis", "text-clip": "clip" });
addStatic("letter-spacing", {
  "tracking-tighter": "-0.8px", "tracking-tight": "-0.4px", "tracking-normal": "0px",
  "tracking-wide": "0.4px", "tracking-wider": "0.8px", "tracking-widest": "1.6px",
});
addStatic("font-family", { "font-sans": "sans-serif", "font-mono": "monospace" });
addStatic("text-align", { "text-left": "left", "text-center": "center", "text-right": "right" });
addStatic("font-size", {
  "text-xs": "12px",
  "text-sm": "14px",
  "text-base": "16px",
  "text-lg": "18px",
  "text-xl": "20px",
  "text-2xl": "24px",
  "text-3xl": "30px",
  "text-4xl": "36px",
  "text-5xl": "48px",
  "text-6xl": "60px",
});
addStatic("user-select", { "select-none": "none", "select-text": "text" });
addStatic("cursor", { "cursor-auto": "auto", "cursor-default": "default", "cursor-pointer": "pointer", "cursor-text": "text" });
addStatic("object-fit", { "object-cover": "cover", "object-contain": "contain", "object-fill": "fill" });
addStatic("scroll-stick", { "scroll-stick-bottom": "bottom", "scroll-stick-none": "none" });
addStatic("box-shadow", {
  "shadow-none": "none",
  "shadow-sm": "0px 1px 2px #00000022",
  shadow: "0px 2px 6px #00000033",
  "shadow-md": "0px 4px 12px #00000044",
  "shadow-lg": "0px 8px 20px #00000055",
});
addStatic("outline", { "outline-none": "none" });
addStatic("outline-width", {
  outline: "1px",
  "outline-0": "0px",
  "outline-1": "1px",
  "outline-2": "2px",
  "outline-4": "4px",
});
addStatic("border-width", { border: "1px", "border-0": "0px", "border-2": "2px", "border-4": "4px" });
for (const side of ["t", "r", "b", "l"]) {
  addStatic(`border-${SIDE_PROP[side]}-width`, { [`border-${side}`]: "1px" });
}
for (const [suffix, width] of [["-0", "0px"], ["-2", "2px"], ["-4", "4px"]]) {
  for (const side of ["t", "r", "b", "l"]) {
    STATIC_UTILITIES[`border-${side}${suffix}`] = [[`border-${SIDE_PROP[side]}-width`, width]];
  }
}

const RADIUS_SCALE = {
  none: "0px",
  sm: "4px",
  "": "6px",
  md: "6px",
  lg: "8px",
  xl: "12px",
  "2xl": "16px",
  "3xl": "24px",
  full: "999px",
};

const FRACTION_PERCENT = {
  "1/2": "50%",
  "1/3": "33.3333%",
  "2/3": "66.6667%",
  "1/4": "25%",
  "3/4": "75%",
  "1/5": "20%",
  "2/5": "40%",
  "3/5": "60%",
  "4/5": "80%",
};

const BREAKPOINTS = { sm: 640, md: 768, lg: 1024, xl: 1280, "2xl": 1536 };
const SIMPLE_VARIANTS = new Set([
  "dark",
  "hover",
  "active",
  "focus",
  "focus-visible",
  "disabled",
  "group-hover",
  "group-active",
  "group-focus",
]);

const KNOWN_COLOR_KEYWORDS = { transparent: "transparent", white: "#ffffff", black: "#000000" };

const EASING_MAP = {
  "ease-linear": "linear",
  "ease-in": "ease-in",
  "ease-out": "ease-out",
  "ease-in-out": "ease-in-out",
};

const SUGGESTION_POOL = [
  ...Object.keys(STATIC_UTILITIES),
  ..."group transition transition-none duration-150 ease-out rounded rounded-md rounded-lg rounded-xl rounded-full p-2 p-4 px-3 py-2 gap-2 w-full h-full bg-transparent text-white border-transparent".split(" "),
];

const PADDING_PROPS = {
  p: ["padding"],
  px: ["padding-left", "padding-right"],
  py: ["padding-top", "padding-bottom"],
  pt: ["padding-top"],
  pr: ["padding-right"],
  pb: ["padding-bottom"],
  pl: ["padding-left"],
};
const MARGIN_PROPS = {
  m: ["margin"],
  mx: ["margin-left", "margin-right"],
  my: ["margin-top", "margin-bottom"],
  mt: ["margin-top"],
  mr: ["margin-right"],
  mb: ["margin-bottom"],
  ml: ["margin-left"],
};
const DIMENSION_PROPS = [
  ["min-w-", "min-width"],
  ["min-h-", "min-height"],
  ["max-w-", "max-width"],
  ["max-h-", "max-height"],
  ["w-", "width"],
  ["h-", "height"],
];
const INSET_PROPS = [
  ["inset-", ["top", "right", "bottom", "left"]],
  ["top-", ["top"]],
  ["right-", ["right"]],
  ["bottom-", ["bottom"]],
  ["left-", ["left"]],
];
const GRID_TRACK_PROPS = [
  ["grid-cols-", "grid-template-columns"],
  ["grid-rows-", "grid-template-rows"],
];
const GRID_SPAN_PROPS = [
  ["col-span-", "grid-column"],
  ["row-span-", "grid-row"],
];
export const utilityInventory = {
  static: Object.keys(STATIC_UTILITIES),
  variants: [...SIMPLE_VARIANTS, "data-[state=open]", "group-data-[active]"],
  breakpoints: BREAKPOINTS,
  colors: Object.keys(KNOWN_COLOR_KEYWORDS),
  spacing: [...Object.keys(PADDING_PROPS), ...Object.keys(MARGIN_PROPS), "gap", "leading"],
  dimensions: [...DIMENSION_PROPS.map(([key]) => key.slice(0, -1)), "size"],
  radius: Object.keys(RADIUS_SCALE).map(key => key ? `rounded-${key}` : "rounded"),
};

const PX_RE = /^(?:\d+(?:\.\d+)?|\.\d+)px$/;

function formatPx(num) {
  const rounded = Math.round(num * 1000) / 1000;
  return `${rounded}px`;
}

function unwrapArbitrary(raw) {
  return raw.startsWith("[") && raw.endsWith("]") && raw.length >= 3 ? raw.slice(1, -1) : null;
}

function parseSpacingPx(raw, allowNegative = false) {
  if (raw === "px") return "1px";
  const arb = unwrapArbitrary(raw);
  if (arb !== null) {
    if (/^-?(?:\d+(?:\.\d+)?|\.\d+)px$/.test(arb) || arb === "0") {
      return arb === "0" ? "0px" : arb;
    }
    return null;
  }
  if (/^\d+(?:\.\d+)?$/.test(raw)) {
    const n = Number(raw);
    if (!Number.isFinite(n) || (!allowNegative && n < 0)) return null;
    return formatPx(n * 4);
  }
  return null;
}

function parseDimension(raw) {
  if (raw === "full") return "100%";
  if (raw === "auto") return "auto";
  if (FRACTION_PERCENT[raw]) return FRACTION_PERCENT[raw];
  const arb = unwrapArbitrary(raw);
  if (arb !== null) {
    return /^(?:\d+(?:\.\d+)?|\.\d+)(?:px|%)$/.test(arb) || arb === "auto" || arb === "0" ? arb : null;
  }
  return parseSpacingPx(raw, false);
}

function isHexColor(s) {
  return /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(s);
}

function isTokenIdent(s) {
  return /^[a-z][a-z0-9-]*$/.test(s);
}

function parseColorValue(raw, allowGradient, knownTokens, errors, fullToken) {
  if (Object.hasOwn(KNOWN_COLOR_KEYWORDS, raw)) return KNOWN_COLOR_KEYWORDS[raw];
  const arb = unwrapArbitrary(raw);
  if (arb !== null) {
    const normalized = arb.replaceAll("_", " ");
    if (
      isHexColor(normalized) ||
      normalized === "transparent" ||
      (allowGradient && normalized.startsWith("linear-gradient(") && normalized.endsWith(")"))
    ) {
      return normalized;
    }
    return null;
  }
  if (!isTokenIdent(raw)) return null;
  if (knownTokens && !knownTokens.has(raw)) {
    const hint = closestMatch(raw, knownTokens);
    errors.push({
      code: "APUS_TOKEN_UNKNOWN",
      token: fullToken,
      message: `unknown theme token \`${raw}\`${hint ? `; did you mean \`${hint}\`?` : "; define it with defineTheme or use a literal color such as [#2563eb]"}`,
    });
  }
  return `var(--${raw})`;
}

function splitVariants(rawToken) {
  const segments = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < rawToken.length; i++) {
    const ch = rawToken[i];
    if (ch === "[") depth += 1;
    else if (ch === "]" && depth > 0) depth -= 1;
    else if (ch === ":" && depth === 0) {
      segments.push(rawToken.slice(start, i));
      start = i + 1;
    }
  }
  segments.push(rawToken.slice(start));
  return { prefixes: segments.slice(0, -1), utility: segments[segments.length - 1] };
}

function parseVariantPrefix(prefix) {
  if (Object.hasOwn(BREAKPOINTS, prefix)) return `min-width:${BREAKPOINTS[prefix]}`;
  if (SIMPLE_VARIANTS.has(prefix)) return prefix;
  const match = prefix.match(/^(group-)?data-\[([a-zA-Z0-9_-]+)(?:=([^\]]+))?\]$/);
  if (!match) return null;
  const base = match[1] ? "group-data:" : "data:";
  return `${base}${match[2]}${match[3] !== undefined ? `=${match[3]}` : ""}`;
}

function editDistance(a, b) {
  const m = a.length;
  const n = b.length;
  if (Math.abs(m - n) > 3) return 4;
  const dp = Array.from({ length: m + 1 }, (_, i) => i);
  for (let j = 1; j <= n; j++) {
    let prev = dp[0];
    dp[0] = j;
    for (let i = 1; i <= m; i++) {
      const temp = dp[i];
      dp[i] = Math.min(dp[i] + 1, dp[i - 1] + 1, prev + (a[i - 1] === b[j - 1] ? 0 : 1));
      prev = temp;
    }
  }
  return dp[m];
}

function closestMatch(target, candidates) {
  let best = null;
  let bestDist = 3;
  for (const cand of candidates) {
    const d = editDistance(target, cand);
    if (d < bestDist) {
      bestDist = d;
      best = cand;
    }
  }
  return best;
}

function applyNeg(neg, px) {
  return neg && !px.startsWith("-") && px !== "0px" ? `-${px}` : px;
}

function pxOrColor(val, widthProp, colorProp, knownTokens, errors, fullToken) {
  const arb = unwrapArbitrary(val);
  if (arb && PX_RE.test(arb)) return [[widthProp, arb]];
  const color = parseColorValue(val, false, knownTokens, errors, fullToken);
  return color ? [[colorProp, color]] : null;
}

function translateUtility(utility, knownTokens, errors, fullToken) {
  if (Object.hasOwn(STATIC_UTILITIES, utility)) return STATIC_UTILITIES[utility];

  const neg = utility.startsWith("-");
  const core = neg ? utility.slice(1) : utility;
  const dash = core.indexOf("-");
  const prefix = dash < 0 ? core : core.slice(0, dash);
  const rest = dash < 0 ? "" : core.slice(dash + 1);

  const padProps = Object.hasOwn(PADDING_PROPS, prefix) ? PADDING_PROPS[prefix] : null;
  if (padProps) {
    if (neg) return null;
    const px = parseSpacingPx(rest, false);
    return px ? padProps.map((prop) => [prop, px]) : null;
  }

  const marginProps = Object.hasOwn(MARGIN_PROPS, prefix) ? MARGIN_PROPS[prefix] : null;
  if (marginProps) {
    const rawPx = parseSpacingPx(rest, true);
    return rawPx ? marginProps.map((prop) => [prop, applyNeg(neg, rawPx)]) : null;
  }

  if (prefix === "leading" && !neg) {
    const px = parseSpacingPx(rest);
    return px && parseFloat(px) > 0 ? [["line-height", px]] : null;
  }
  if (prefix === "tracking" && !neg) {
    const px = unwrapArbitrary(rest);
    return px && PX_RE.test(px.replace(/^-/, "")) ? [["letter-spacing", px]] : null;
  }
  if (core.startsWith("gap-")) {
    if (neg) return null;
    const px = parseSpacingPx(core.slice(4), false);
    return px ? [["gap", px]] : null;
  }

  for (const [dimPrefix, prop] of DIMENSION_PROPS) {
    if (!core.startsWith(dimPrefix)) continue;
    if (neg) return null;
    const dim = parseDimension(core.slice(dimPrefix.length));
    return dim ? [[prop, dim]] : null;
  }

  if (core.startsWith("size-")) {
    if (neg) return null;
    const dim = parseDimension(core.slice(5));
    return dim ? [["width", dim], ["height", dim]] : null;
  }

  for (const [insetPrefix, props] of INSET_PROPS) {
    if (!core.startsWith(insetPrefix)) continue;
    const rawPx = parseSpacingPx(core.slice(insetPrefix.length), true);
    if (!rawPx) return null;
    const px = applyNeg(neg, rawPx);
    return props.map((prop) => [prop, px]);
  }

  if (core.startsWith("z-")) {
    const val = core.slice(2);
    const numStr = unwrapArbitrary(val) ?? val;
    if (!/^-?\d+$/.test(numStr)) return null;
    return [["z-index", neg && !numStr.startsWith("-") ? `-${numStr}` : numStr]];
  }

  if (neg) return null;

  for (const [trackPrefix, prop] of GRID_TRACK_PROPS) {
    if (!utility.startsWith(trackPrefix)) continue;
    const val = utility.slice(trackPrefix.length);
    const arb = unwrapArbitrary(val);
    if (arb !== null) return [[prop, arb.replaceAll("_", " ")]];
    if (/^[1-9]\d?$/.test(val)) {
      const n = Number(val);
      if (n >= 1 && n <= 12) return [[prop, Array(n).fill("1fr").join(" ")]];
    }
    return null;
  }

  for (const [spanPrefix, prop] of GRID_SPAN_PROPS) {
    if (!utility.startsWith(spanPrefix)) continue;
    const val = utility.slice(spanPrefix.length);
    return /^[1-9]\d?$/.test(val) ? [[prop, `span ${val}`]] : null;
  }

  if (utility === "rounded") return [["border-radius", RADIUS_SCALE[""]]];
  if (utility.startsWith("rounded-")) {
    const val = utility.slice(8);
    if (RADIUS_SCALE[val]) return [["border-radius", RADIUS_SCALE[val]]];
    const arb = unwrapArbitrary(val);
    return arb && PX_RE.test(arb) ? [["border-radius", arb]] : null;
  }

  if (utility.startsWith("opacity-")) {
    const val = utility.slice(8);
    const arb = unwrapArbitrary(val);
    if (arb !== null) {
      const n = Number(arb);
      return Number.isFinite(n) && n >= 0 && n <= 1 ? [["opacity", String(n)]] : null;
    }
    if (/^\d{1,3}$/.test(val)) {
      const n = Number(val);
      if (n >= 0 && n <= 100) return [["opacity", String(n / 100)]];
    }
    return null;
  }

  if (utility.startsWith("shadow-")) {
    const arb = unwrapArbitrary(utility.slice(7));
    return arb !== null ? [["box-shadow", arb.replaceAll("_", " ")]] : null;
  }

  if (utility.startsWith("outline-")) {
    return pxOrColor(utility.slice(8), "outline-width", "outline-color", knownTokens, errors, fullToken);
  }

  if (utility.startsWith("border-")) {
    const body = utility.slice(7);
    const sideMatch = body.match(/^([trbl])-(.+)$/);
    if (sideMatch) {
      const side = SIDE_PROP[sideMatch[1]];
      return pxOrColor(sideMatch[2], `border-${side}-width`, `border-${side}-color`, knownTokens, errors, fullToken);
    }
    return pxOrColor(body, "border-width", "border-color", knownTokens, errors, fullToken);
  }

  if (utility.startsWith("caret-")) {
    const color = parseColorValue(utility.slice(6), true, knownTokens, errors, fullToken);
    return color ? [["caret-color", color]] : null;
  }

  if (utility.startsWith("bg-")) {
    const color = parseColorValue(utility.slice(3), true, knownTokens, errors, fullToken);
    return color ? [["background", color]] : null;
  }

  if (utility.startsWith("text-")) {
    return pxOrColor(utility.slice(5), "font-size", "color", knownTokens, errors, fullToken);
  }

  return null;
}

export function compileClassString(raw, { knownTokens = null } = {}) {
  const base = [];
  const variants = [];
  const errors = [];
  let isGroup = false;
  const transitions = new Map();

  const recordTransition = (condKey, conds, patch) => {
    const existing = transitions.get(condKey) ?? { conds, enabled: false, none: false, duration: null, easing: null };
    Object.assign(existing, patch);
    transitions.set(condKey, existing);
  };

  for (const fullToken of raw.split(/\s+/).filter(Boolean)) {
    const { prefixes, utility } = splitVariants(fullToken);
    if (utility === "group" && prefixes.length === 0) {
      isGroup = true;
      continue;
    }

    const conds = [];
    let badVariant = false;
    for (const prefix of prefixes) {
      const parsed = parseVariantPrefix(prefix);
      if (!parsed) {
        errors.push({
          code: "APUS_CLASS_UNKNOWN",
          token: fullToken,
          message: `unknown variant \`${prefix}:\` in \`${fullToken}\``,
        });
        badVariant = true;
        break;
      }
      conds.push(parsed);
    }
    if (badVariant) continue;

    const condKey = conds.join("|");
    if (utility === "transition" || utility === "transition-colors" || utility === "transition-opacity") {
      recordTransition(condKey, conds, { enabled: true, none: false });
      continue;
    }
    if (utility === "transition-none") {
      recordTransition(condKey, conds, { enabled: false, none: true });
      continue;
    }
    if (utility.startsWith("duration-")) {
      const val = utility.slice(9);
      const arb = unwrapArbitrary(val);
      const dur = arb && /^\d+(?:\.\d+)?(?:ms|s)$/.test(arb) ? arb : /^\d+$/.test(val) ? `${val}ms` : null;
      if (dur) {
        recordTransition(condKey, conds, { enabled: true, none: false, duration: dur });
        continue;
      }
    }
    if (EASING_MAP[utility]) {
      recordTransition(condKey, conds, { enabled: true, none: false, easing: EASING_MAP[utility] });
      continue;
    }

    const decls = translateUtility(utility, knownTokens, errors, fullToken);
    if (!decls) {
      const hint = closestMatch(utility, SUGGESTION_POOL);
      errors.push({
        code: "APUS_CLASS_UNKNOWN",
        token: fullToken,
        message: `unknown class \`${fullToken}\`${hint ? `; did you mean \`${hint}\`?` : ""}`,
      });
      continue;
    }

    for (const [k, v] of decls) {
      if (conds.length === 0) base.push([k, v]);
      else variants.push([conds, k, v]);
    }
  }

  for (const tr of transitions.values()) {
    const val = tr.none ? "none" : `${tr.duration ?? "150ms"} ${tr.easing ?? "ease-out"}`;
    if (tr.conds.length === 0) base.push(["transition", val]);
    else variants.push([tr.conds, "transition", val]);
  }

  return { base, variants, isGroup, errors };
}
