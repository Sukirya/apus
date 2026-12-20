#!/usr/bin/env node

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";

const IR_VERSION = 1;
const DEFAULT_WIDTH = 400;
const DEFAULT_HEIGHT = 300;

function stripComments(src) {
  let out = "";
  let i = 0;
  const n = src.length;
  let quote = null;
  while (i < n) {
    const c = src[i];
    if (quote) {
      out += c;
      if (c === "\\" && i + 1 < n) {
        out += src[i + 1];
        i += 2;
        continue;
      }
      if (c === quote) quote = null;
      i++;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") {
      quote = c;
      out += c;
      i++;
      continue;
    }
    if (c === "/" && src[i + 1] === "/") {
      while (i < n && src[i] !== "\n") i++;
      continue;
    }
    if (c === "/" && src[i + 1] === "*") {
      const end = src.indexOf("*/", i + 2);
      if (end === -1) throw new Error("unterminated block comment");
      i = end + 2;
      continue;
    }
    out += c;
    i++;
  }
  return out;
}

function tokenize(rawSrc) {
  const src = stripComments(rawSrc);
  const tokens = [];
  let i = 0;
  const n = src.length;
  while (i < n) {
    if (src.startsWith("{/*", i)) {
      const end = src.indexOf("*/}", i + 3);
      if (end === -1) throw new Error(`unterminated JSX comment at offset ${i}`);
      i = end + 3;
      continue;
    }
    if (src[i] === "<") {
      if (src[i + 1] === "/") {
        const end = src.indexOf(">", i + 2);
        if (end === -1) throw new Error(`unterminated closing tag at offset ${i}`);
        const name = src.slice(i + 2, end).trim();
        tokens.push({ kind: "close", name });
        i = end + 1;
        continue;
      }
      let j = i + 1;
      let name = "";
      while (j < n && /[A-Za-z0-9_-]/.test(src[j])) name += src[j++];
      if (!name) throw new Error(`expected tag name at offset ${i}`);
      const attrs = {};
      let selfClosing = false;
      for (;;) {
        while (j < n && /\s/.test(src[j])) j++;
        if (j >= n) throw new Error(`unterminated tag <${name}>`);
        if (src[j] === "/" && src[j + 1] === ">") {
          selfClosing = true;
          j += 2;
          break;
        }
        if (src[j] === ">") {
          j += 1;
          break;
        }
        let attr = "";
        while (j < n && /[A-Za-z0-9_:-]/.test(src[j])) attr += src[j++];
        if (!attr) throw new Error(`unexpected character '${src[j]}' in <${name}> at offset ${j}`);
        while (j < n && /\s/.test(src[j])) j++;
        if (src[j] !== "=") throw new Error(`expected '=' after attribute '${attr}' in <${name}>`);
        j++;
        while (j < n && /\s/.test(src[j])) j++;
        const quote = src[j];
        if (quote !== '"' && quote !== "'") {
          throw new Error(`expected quoted attribute value for '${attr}' in <${name}>`);
        }
        j++;
        let value = "";
        while (j < n && src[j] !== quote) value += src[j++];
        if (j >= n) throw new Error(`unterminated attribute value for '${attr}'`);
        j++;
        attrs[attr] = value;
      }
      tokens.push({ kind: "open", name, attrs, selfClosing });
      i = j;
      continue;
    }
    let text = "";
    while (i < n && src[i] !== "<" && !src.startsWith("{/*", i)) text += src[i++];
    tokens.push({ kind: "text", value: text });
  }
  return tokens;
}

function parse(tokens) {
  let pos = 0;
  function parseElement() {
    const open = tokens[pos++];
    if (!open || open.kind !== "open") throw new Error("expected opening element");
    if (open.name !== "view" && open.name !== "text") {
      throw new Error(`unsupported element <${open.name}> (spike supports <view> and <text>)`);
    }
    const node = {
      id: open.attrs.id ?? `${open.name}-${pos}`,
      type: open.name,
      props: {},
      style: parseStyle(open.attrs.style ?? ""),
      children: [],
      text: null,
    };
    if (open.selfClosing) return node;
    let textParts = [];
    for (;;) {
      const tok = tokens[pos];
      if (!tok) throw new Error(`unclosed <${open.name}>`);
      if (tok.kind === "close") {
        pos++;
        if (tok.name !== open.name) {
          throw new Error(`mismatched closing tag </${tok.name}> for <${open.name}>`);
        }
        break;
      }
      if (tok.kind === "text") {
        pos++;
        textParts.push(tok.value);
        continue;
      }
      if (open.name === "text") throw new Error("<text> cannot contain child elements");
      node.children.push(parseElement());
    }
    if (open.name === "text") {
      node.text = textParts.join("").replace(/\s+/g, " ").trim();
    }
    return node;
  }
  while (pos < tokens.length && tokens[pos].kind !== "open") pos++;
  if (pos >= tokens.length) throw new Error("no JSX element found in source");
  const root = parseElement();
  return root;
}

function parseStyle(css) {
  const out = {};
  for (const decl of css.split(";")) {
    const trimmed = decl.trim();
    if (!trimmed) continue;
    const colon = trimmed.indexOf(":");
    if (colon === -1) throw new Error(`invalid style declaration '${trimmed}'`);
    const prop = trimmed.slice(0, colon).trim();
    const value = trimmed.slice(colon + 1).trim();
    if (!prop || !value) throw new Error(`invalid style declaration '${trimmed}'`);
    out[prop] = value;
  }
  return out;
}

export function compile(source, { width = DEFAULT_WIDTH, height = DEFAULT_HEIGHT } = {}) {
  const tokens = tokenize(source);
  const root = parse(tokens);
  return { version: IR_VERSION, width, height, root };
}

function main() {
  const [, , input, output] = process.argv;
  if (!input) {
    console.error("usage: node spike.mjs <input.tsx> [output.ir.json]");
    process.exit(2);
  }
  const src = readFileSync(input, "utf8");
  const t0 = performance.now();
  const ir = compile(src);
  const ms = performance.now() - t0;
  const json = JSON.stringify(ir, null, 2) + "\n";
  if (output) {
    mkdirSync(dirname(resolve(output)), { recursive: true });
    writeFileSync(output, json, "utf8");
    console.log(`compiled ${input} -> ${output} (${json.length} bytes, ${ms.toFixed(2)} ms)`);
  } else {
    process.stdout.write(json);
  }
}

main();
