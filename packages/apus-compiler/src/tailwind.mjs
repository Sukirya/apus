const STATIC_UTILITIES = {
  flex: [["display", "flex"]],
  grid: [["display", "grid"]],
  hidden: [["display", "none"]],
  "flex-row": [["flex-direction", "row"]],
  "flex-col": [["flex-direction", "column"]],
  "flex-wrap": [["flex-wrap", "wrap"]],
  "flex-nowrap": [["flex-wrap", "nowrap"]],
  "flex-1": [
    ["flex-grow", "1"],
    ["flex-shrink", "1"],
  ],
  "flex-none": [
    ["flex-grow", "0"],
    ["flex-shrink", "0"],
  ],
  grow: [["flex-grow", "1"]],
  "grow-0": [["flex-grow", "0"]],
  shrink: [["flex-shrink", "1"]],
  "shrink-0": [["flex-shrink", "0"]],
  "items-start": [["align-items", "start"]],
  "items-center": [["align-items", "center"]],
  "items-end": [["align-items", "end"]],
  "items-stretch": [["align-items", "stretch"]],
  "justify-start": [["justify-content", "start"]],
  "justify-center": [["justify-content", "center"]],
  "justify-end": [["justify-content", "end"]],
  "justify-between": [["justify-content", "space-between"]],
  relative: [["position", "relative"]],
  absolute: [["position", "absolute"]],
  "overflow-visible": [["overflow", "visible"]],
  "overflow-hidden": [["overflow", "hidden"]],
  "overflow-scroll": [["overflow", "scroll"]],
  "overflow-auto": [["overflow", "auto"]],
  "font-normal": [["font-weight", "400"]],
  "font-medium": [["font-weight", "400"]],
  "font-semibold": [["font-weight", "600"]],
  "font-bold": [["font-weight", "700"]],
  "font-sans": [["font-family", "sans-serif"]],
  "font-mono": [["font-family", "monospace"]],
  "text-left": [["text-align", "left"]],
  "text-center": [["text-align", "center"]],
  "text-right": [["text-align", "right"]],
  "text-xs": [["font-size", "12px"]],
  "text-sm": [["font-size", "14px"]],
  "text-base": [["font-size", "16px"]],
  "text-lg": [["font-size", "18px"]],
  "text-xl": [["font-size", "20px"]],
  "text-2xl": [["font-size", "24px"]],
  "text-3xl": [["font-size", "30px"]],
  "select-none": [["user-select", "none"]],
  "select-text": [["user-select", "text"]],
  "cursor-auto": [["cursor", "auto"]],
  "cursor-default": [["cursor", "default"]],
  "cursor-pointer": [["cursor", "pointer"]],
  "cursor-text": [["cursor", "text"]],
  "object-cover": [["object-fit", "cover"]],
  "object-contain": [["object-fit", "contain"]],
  "object-fill": [["object-fit", "fill"]],
  "scroll-stick-bottom": [["scroll-stick", "bottom"]],
  "scroll-stick-none": [["scroll-stick", "none"]],
  "shadow-none": [["box-shadow", "none"]],
  "shadow-sm": [["box-shadow", "0px 1px 2px #00000022"]],
  shadow: [["box-shadow", "0px 2px 6px #00000033"]],
  "shadow-md": [["box-shadow", "0px 4px 12px #00000044"]],
  "shadow-lg": [["box-shadow", "0px 8px 20px #00000055"]],
  "outline-none": [["outline", "none"]],
  outline: [["outline-width", "1px"]],
  "outline-0": [["outline-width", "0px"]],
  "outline-1": [["outline-width", "1px"]],
  "outline-2": [["outline-width", "2px"]],
  "outline-4": [["outline-width", "4px"]],
  border: [["border-width", "1px"]],
  "border-0": [["border-width", "0px"]],
  "border-2": [["border-width", "2px"]],
  "border-4": [["border-width", "4px"]],
  "border-t": [["border-top-width", "1px"]],
  "border-r": [["border-right-width", "1px"]],
  "border-b": [["border-bottom-width", "1px"]],
  "border-l": [["border-left-width", "1px"]],
  "border-t-0": [["border-top-width", "0px"]],
  "border-r-0": [["border-right-width", "0px"]],
  "border-b-0": [["border-bottom-width", "0px"]],
  "border-l-0": [["border-left-width", "0px"]],
  "border-t-2": [["border-top-width", "2px"]],
  "border-r-2": [["border-right-width", "2px"]],
  "border-b-2": [["border-bottom-width", "2px"]],
  "border-l-2": [["border-left-width", "2px"]],
  "border-t-4": [["border-top-width", "4px"]],
  "border-r-4": [["border-right-width", "4px"]],
  "border-b-4": [["border-bottom-width", "4px"]],
  "border-l-4": [["border-left-width", "4px"]],
};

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

const SIMPLE_VARIANTS = new Set([
  "hover",
  "active",
  "focus",
  "focus-visible",
  "disabled",
  "group-hover",
  "group-active",
  "group-focus",
]);

const KNOWN_COLOR_KEYWORDS = {
  transparent: "transparent",
  white: "#ffffff",
  black: "#000000",
};

const EASING_MAP = {
  "ease-linear": "linear",
  "ease-in": "ease-in",
  "ease-out": "ease-out",
  "ease-in-out": "ease-in-out",
};

const SIDE_PROP = {
  t: "top",
  r: "right",
  b: "bottom",
  l: "left",
};

const SUGGESTION_POOL = [
  ...Object.keys(STATIC_UTILITIES),
  "group",
  "transition",
  "transition-none",
  "duration-150",
  "ease-out",
  "rounded",
  "rounded-md",
  "rounded-lg",
  "rounded-xl",
  "rounded-full",
  "p-2",
  "p-4",
  "px-3",
  "py-2",
  "gap-2",
  "w-full",
  "h-full",
  "bg-transparent",
  "text-white",
  "border-transparent",
];

function formatPx(num) {
  const rounded = Math.round(num * 1000) / 1000;
  return `${rounded}px`;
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
    if (/^(?:\d+(?:\.\d+)?|\.\d+)(?:px|%)$/.test(arb) || arb === "auto" || arb === "0") {
      return arb;
    }
    return null;
  }
  return parseSpacingPx(raw, false);
}

function unwrapArbitrary(raw) {
  if (raw.startsWith("[") && raw.endsWith("]") && raw.length >= 3) {
    return raw.slice(1, -1);
  }
  return null;
}

function isHexColor(s) {
  return /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(s);
}

function isTokenIdent(s) {
  return /^[a-z][a-z0-9-]*$/.test(s);
}

function parseColorValue(raw, allowGradient, knownTokens, errors, fullToken) {
  if (KNOWN_COLOR_KEYWORDS[raw]) {
    return KNOWN_COLOR_KEYWORDS[raw];
  }
  const arb = unwrapArbitrary(raw);
  if (arb !== null) {
    const normalized = arb.replaceAll("_", " ");
    if (isHexColor(normalized) || normalized === "transparent") {
      return normalized;
    }
    if (allowGradient && normalized.startsWith("linear-gradient(") && normalized.endsWith(")")) {
      return normalized;
    }
    return null;
  }
  if (isTokenIdent(raw)) {
    if (knownTokens && knownTokens.size > 0 && !knownTokens.has(raw)) {
      const hint = closestMatch(raw, knownTokens);
      errors.push({
        code: "APUS_TOKEN_UNKNOWN",
        token: fullToken,
        message: `unknown theme token \`${raw}\`${hint ? `; did you mean \`${hint}\`?` : ""}`,
      });
    }
    return `var(--${raw})`;
  }
  return null;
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
  return {
    prefixes: segments.slice(0, -1),
    utility: segments[segments.length - 1],
  };
}

function parseVariantPrefix(prefix) {
  if (SIMPLE_VARIANTS.has(prefix)) return prefix;
  const dataMatch = prefix.match(/^(group-)?data-\[([a-zA-Z0-9_-]+)(?:=([^\]]+))?\]$/);
  if (dataMatch) {
    const groupPrefix = dataMatch[1] ? "group-data:" : "data:";
    const key = dataMatch[2];
    const value = dataMatch[3];
    return value !== undefined ? `${groupPrefix}${key}=${value}` : `${groupPrefix}${key}`;
  }
  return null;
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
      const cost = a[i - 1] === b[j - 1] ? 0 : 1;
      dp[i] = Math.min(dp[i] + 1, dp[i - 1] + 1, prev + cost);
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

function translateUtility(utility, knownTokens, errors, fullToken) {
  if (STATIC_UTILITIES[utility]) {
    return STATIC_UTILITIES[utility];
  }

  const neg = utility.startsWith("-");
  const core = neg ? utility.slice(1) : utility;

  if (core.startsWith("p-") || core.startsWith("px-") || core.startsWith("py-") || core.startsWith("pt-") || core.startsWith("pr-") || core.startsWith("pb-") || core.startsWith("pl-")) {
    if (neg) return null;
    const dash = core.indexOf("-");
    const prefix = core.slice(0, dash);
    const px = parseSpacingPx(core.slice(dash + 1), false);
    if (!px) return null;
    if (prefix === "p") return [["padding", px]];
    if (prefix === "px") {
      return [
        ["padding-left", px],
        ["padding-right", px],
      ];
    }
    if (prefix === "py") {
      return [
        ["padding-top", px],
        ["padding-bottom", px],
      ];
    }
    return [[`padding-${SIDE_PROP[prefix[1]]}`, px]];
  }

  if (core.startsWith("m-") || core.startsWith("mx-") || core.startsWith("my-") || core.startsWith("mt-") || core.startsWith("mr-") || core.startsWith("mb-") || core.startsWith("ml-")) {
    const dash = core.indexOf("-");
    const prefix = core.slice(0, dash);
    const rawPx = parseSpacingPx(core.slice(dash + 1), true);
    if (!rawPx) return null;
    const px = neg && !rawPx.startsWith("-") && rawPx !== "0px" ? `-${rawPx}` : rawPx;
    if (prefix === "m") return [["margin", px]];
    if (prefix === "mx") {
      return [
        ["margin-left", px],
        ["margin-right", px],
      ];
    }
    if (prefix === "my") {
      return [
        ["margin-top", px],
        ["margin-bottom", px],
      ];
    }
    return [[`margin-${SIDE_PROP[prefix[1]]}`, px]];
  }

  if (core.startsWith("gap-") && !neg) {
    const px = parseSpacingPx(core.slice(4), false);
    return px ? [["gap", px]] : null;
  }

  for (const [prefix, prop] of [
    ["min-w-", "min-width"],
    ["min-h-", "min-height"],
    ["max-w-", "max-width"],
    ["max-h-", "max-height"],
    ["w-", "width"],
    ["h-", "height"],
  ]) {
    if (core.startsWith(prefix) && !neg) {
      const dim = parseDimension(core.slice(prefix.length));
      return dim ? [[prop, dim]] : null;
    }
  }

  if (core.startsWith("size-") && !neg) {
    const dim = parseDimension(core.slice(5));
    return dim
      ? [
          ["width", dim],
          ["height", dim],
        ]
      : null;
  }

  for (const [prefix, props] of [
    ["inset-", ["top", "right", "bottom", "left"]],
    ["top-", ["top"]],
    ["right-", ["right"]],
    ["bottom-", ["bottom"]],
    ["left-", ["left"]],
  ]) {
    if (core.startsWith(prefix)) {
      const rawPx = parseSpacingPx(core.slice(prefix.length), true);
      if (!rawPx) return null;
      const px = neg && !rawPx.startsWith("-") && rawPx !== "0px" ? `-${rawPx}` : rawPx;
      return props.map((prop) => [prop, px]);
    }
  }

  if (core.startsWith("z-")) {
    const val = core.slice(2);
    const arb = unwrapArbitrary(val);
    const numStr = arb ?? val;
    if (!/^-?\d+$/.test(numStr)) return null;
    const z = neg && !numStr.startsWith("-") ? `-${numStr}` : numStr;
    return [["z-index", z]];
  }

  if (neg) return null;

  if (utility.startsWith("grid-cols-")) {
    const val = utility.slice(10);
    const arb = unwrapArbitrary(val);
    if (arb !== null) return [["grid-template-columns", arb.replaceAll("_", " ")]];
    if (/^[1-9]\d?$/.test(val)) {
      const n = Number(val);
      if (n >= 1 && n <= 12) return [["grid-template-columns", Array(n).fill("1fr").join(" ")]];
    }
    return null;
  }

  if (utility.startsWith("grid-rows-")) {
    const val = utility.slice(10);
    const arb = unwrapArbitrary(val);
    if (arb !== null) return [["grid-template-rows", arb.replaceAll("_", " ")]];
    if (/^[1-9]\d?$/.test(val)) {
      const n = Number(val);
      if (n >= 1 && n <= 12) return [["grid-template-rows", Array(n).fill("1fr").join(" ")]];
    }
    return null;
  }

  if (utility.startsWith("col-span-")) {
    const val = utility.slice(9);
    if (/^[1-9]\d?$/.test(val)) return [["grid-column", `span ${val}`]];
    return null;
  }

  if (utility.startsWith("row-span-")) {
    const val = utility.slice(9);
    if (/^[1-9]\d?$/.test(val)) return [["grid-row", `span ${val}`]];
    return null;
  }

  if (utility === "rounded") {
    return [["border-radius", RADIUS_SCALE[""]]];
  }
  if (utility.startsWith("rounded-")) {
    const val = utility.slice(8);
    if (RADIUS_SCALE[val]) return [["border-radius", RADIUS_SCALE[val]]];
    const arb = unwrapArbitrary(val);
    if (arb && /^(?:\d+(?:\.\d+)?|\.\d+)px$/.test(arb)) return [["border-radius", arb]];
    return null;
  }

  if (utility.startsWith("opacity-")) {
    const val = utility.slice(8);
    const arb = unwrapArbitrary(val);
    if (arb !== null) {
      const n = Number(arb);
      if (Number.isFinite(n) && n >= 0 && n <= 1) return [["opacity", String(n)]];
      return null;
    }
    if (/^\d{1,3}$/.test(val)) {
      const n = Number(val);
      if (n >= 0 && n <= 100) return [["opacity", String(n / 100)]];
    }
    return null;
  }

  if (utility.startsWith("shadow-")) {
    const arb = unwrapArbitrary(utility.slice(7));
    if (arb !== null) return [["box-shadow", arb.replaceAll("_", " ")]];
    return null;
  }

  if (utility.startsWith("outline-")) {
    const val = utility.slice(8);
    const arb = unwrapArbitrary(val);
    if (arb && /^(?:\d+(?:\.\d+)?|\.\d+)px$/.test(arb)) {
      return [["outline-width", arb]];
    }
    const color = parseColorValue(val, false, knownTokens, errors, fullToken);
    if (color) return [["outline-color", color]];
    return null;
  }

  if (utility.startsWith("border-")) {
    const rest = utility.slice(7);
    const sideMatch = rest.match(/^([trbl])-(.+)$/);
    if (sideMatch) {
      const side = SIDE_PROP[sideMatch[1]];
      const val = sideMatch[2];
      const arb = unwrapArbitrary(val);
      if (arb && /^(?:\d+(?:\.\d+)?|\.\d+)px$/.test(arb)) {
        return [[`border-${side}-width`, arb]];
      }
      const color = parseColorValue(val, false, knownTokens, errors, fullToken);
      if (color) return [[`border-${side}-color`, color]];
      return null;
    }
    const arb = unwrapArbitrary(rest);
    if (arb && /^(?:\d+(?:\.\d+)?|\.\d+)px$/.test(arb)) {
      return [["border-width", arb]];
    }
    const color = parseColorValue(rest, false, knownTokens, errors, fullToken);
    if (color) return [["border-color", color]];
    return null;
  }

  if (utility.startsWith("bg-")) {
    const val = utility.slice(3);
    const color = parseColorValue(val, true, knownTokens, errors, fullToken);
    if (color) return [["background", color]];
    return null;
  }

  if (utility.startsWith("text-")) {
    const val = utility.slice(5);
    const arb = unwrapArbitrary(val);
    if (arb && /^(?:\d+(?:\.\d+)?|\.\d+)px$/.test(arb)) {
      return [["font-size", arb]];
    }
    const color = parseColorValue(val, false, knownTokens, errors, fullToken);
    if (color) return [["color", color]];
    return null;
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

  const tokens = raw.split(/\s+/).filter(Boolean);
  for (const fullToken of tokens) {
    const { prefixes, utility } = splitVariants(fullToken);
    if (utility === "group" && prefixes.length === 0) {
      isGroup = true;
      continue;
    }

    const conds = [];
    let badVariant = false;
    for (const p of prefixes) {
      const parsed = parseVariantPrefix(p);
      if (!parsed) {
        errors.push({
          code: "APUS_CLASS_UNKNOWN",
          token: fullToken,
          message: `unknown variant \`${p}:\` in \`${fullToken}\``,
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
      if (conds.length === 0) {
        base.push([k, v]);
      } else {
        variants.push([conds, k, v]);
      }
    }
  }

  for (const tr of transitions.values()) {
    const val = tr.none ? "none" : `${tr.duration ?? "150ms"} ${tr.easing ?? "ease-out"}`;
    if (tr.conds.length === 0) {
      base.push(["transition", val]);
    } else {
      variants.push([tr.conds, "transition", val]);
    }
  }

  return { base, variants, isGroup, errors };
}
