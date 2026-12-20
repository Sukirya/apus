import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const INTRINSICS = new Set(["view", "text", "input", "image", "img"]);
const STYLE_PROPERTIES = new Set(
  JSON.parse(readFileSync(new URL("./style-properties.json", import.meta.url), "utf8"))
);

const RUNTIME_TYPES = fileURLToPath(
  new URL("../../apus-runtime/src/index.d.ts", import.meta.url)
);
const JSX_SHIM_PATH = resolve(dirname(fileURLToPath(import.meta.url)), "__apus_jsx.d.ts");
const JSX_SHIM_SOURCE = `
declare namespace JSX {
  type Element = number;
  interface ElementChildrenAttribute { children: {}; }
  interface IntrinsicElements {
    view: import("@apus/runtime").ViewProps & { children?: unknown };
    text: import("@apus/runtime").TextProps & { children?: unknown };
    input: import("@apus/runtime").InputProps & { children?: unknown };
    image: import("@apus/runtime").ImageProps & { children?: unknown };
    img: import("@apus/runtime").ImageProps & { children?: unknown };
  }
}
`;

const TYPE_CHECK_OPTIONS = {
  target: ts.ScriptTarget.ES2022,
  module: ts.ModuleKind.ESNext,
  moduleResolution: ts.ModuleResolutionKind.Bundler,
  jsx: ts.JsxEmit.Preserve,
  noEmit: true,
  skipLibCheck: true,
  strict: true,
  types: [],
};

function isStaticExpr(expr) {
  return (
    ts.isStringLiteralLike(expr) ||
    ts.isNumericLiteral(expr) ||
    expr.kind === ts.SyntaxKind.TrueKeyword ||
    expr.kind === ts.SyntaxKind.FalseKeyword ||
    expr.kind === ts.SyntaxKind.NullKeyword
  );
}

function normalizeJsxText(raw) {
  const collapsed = raw.replace(/\s+/g, " ");
  return collapsed.trim();
}

function wrapGetter(factory, expr) {
  return factory.createArrowFunction(
    undefined,
    undefined,
    [],
    undefined,
    factory.createToken(ts.SyntaxKind.EqualsGreaterThanToken),
    expr
  );
}

function buildTextContentExpr(factory, children, visit) {
  const parts = [];
  let hasDynamic = false;

  for (const child of children) {
    if (ts.isJsxText(child)) {
      const text = normalizeJsxText(child.getText());
      if (text.length > 0) {
        parts.push({ dynamic: false, value: text });
      }
    } else if (ts.isJsxExpression(child) && child.expression) {
      const visited = visit(child.expression);
      if (ts.isStringLiteralLike(visited) || ts.isNumericLiteral(visited)) {
        parts.push({ dynamic: false, value: visited.text });
      } else {
        hasDynamic = true;
        parts.push({ dynamic: true, expr: visited });
      }
    }
  }

  if (parts.length === 0) {
    return factory.createStringLiteral("");
  }

  if (!hasDynamic) {
    return factory.createStringLiteral(parts.map((p) => p.value).join(" "));
  }

  let expr;
  if (parts.length === 1 && parts[0].dynamic) {
    if (ts.isArrowFunction(parts[0].expr)) {
      return parts[0].expr;
    }
    expr = parts[0].expr;
  } else {
    const terms = parts.map((p) =>
      p.dynamic ? p.expr : factory.createStringLiteral(p.value)
    );
    expr = terms[0];
    for (let i = 1; i < terms.length; i++) {
      const needSpace =
        (!parts[i - 1].dynamic && !parts[i - 1].value.endsWith(" ")) ||
        (!parts[i].dynamic && !parts[i].value.startsWith(" "));
      if (needSpace && (parts[i - 1].dynamic || parts[i].dynamic)) {
        expr = factory.createBinaryExpression(
          expr,
          ts.SyntaxKind.PlusToken,
          factory.createStringLiteral(" ")
        );
      }
      expr = factory.createBinaryExpression(expr, ts.SyntaxKind.PlusToken, terms[i]);
    }
  }

  return wrapGetter(factory, expr);
}

function buildPropsObject(factory, attributes, visit, tag) {
  const isIntrinsic = INTRINSICS.has(tag);
  const props = [];
  for (const attr of attributes.properties) {
    if (ts.isJsxSpreadAttribute(attr)) {
      props.push(factory.createSpreadAssignment(visit(attr.expression)));
      continue;
    }
    const name = attr.name.getText();
    let value;
    if (!attr.initializer) {
      value = factory.createTrue();
    } else if (ts.isStringLiteral(attr.initializer)) {
      value = factory.createStringLiteral(attr.initializer.text);
    } else if (ts.isJsxExpression(attr.initializer) && attr.initializer.expression) {
      const inner = visit(attr.initializer.expression);
      const wrapReactiveProp =
        (isIntrinsic &&
          (name === "style" ||
            (tag === "input" && name === "value") ||
            ((tag === "image" || tag === "img") && name === "src"))) ||
        (tag === "Show" && (name === "when" || name === "fallback")) ||
        (tag === "For" && name === "each");
      if (wrapReactiveProp && !isStaticExpr(inner) && !ts.isArrowFunction(inner)) {
        value = wrapGetter(factory, inner);
      } else {
        value = inner;
      }
    } else {
      continue;
    }
    props.push(factory.createPropertyAssignment(factory.createIdentifier(name), value));
  }
  return factory.createObjectLiteralExpression(props, false);
}

function createApusTransformer(options) {
  return (context) => {
    const { factory } = context;
    const runtimeCall = (name, args) =>
      factory.createCallExpression(
        factory.createIdentifier(`__apus_${name}`),
        undefined,
        args
      );

    return (sourceFile) => {
      const used = new Set();
      let defaultExportName = null;

      function transformChildren(children, visit) {
        const out = [];
        for (const child of children) {
          if (ts.isJsxText(child)) {
            const cleaned = normalizeJsxText(child.getText());
            if (cleaned.length > 0) {
              used.add("text");
              out.push(runtimeCall("text", [factory.createStringLiteral(cleaned)]));
            }
          } else if (
            ts.isJsxElement(child) ||
            ts.isJsxSelfClosingElement(child) ||
            ts.isJsxFragment(child)
          ) {
            out.push(visit(child));
          } else if (ts.isJsxExpression(child) && child.expression) {
            out.push(visit(child.expression));
          }
        }
        return out;
      }

      function transformJsx(tagNameNode, attributes, children, visit) {
        const tag = tagNameNode.getText();

        if (tag === "text") {
          used.add("text");
          const args = [buildTextContentExpr(factory, children, visit)];
          if (attributes.properties.length > 0) {
            args.push(buildPropsObject(factory, attributes, visit, tag));
          }
          return runtimeCall("text", args);
        }

        if (tag === "input" || tag === "image" || tag === "img") {
          const kind = tag === "input" ? "input" : "image";
          used.add(kind);
          return runtimeCall(kind, [buildPropsObject(factory, attributes, visit, tag)]);
        }

        if (tag === "view") {
          used.add("view");
          const propsObj = buildPropsObject(factory, attributes, visit, tag);
          return runtimeCall("view", [propsObj, ...transformChildren(children, visit)]);
        }

        const propsObj = buildPropsObject(factory, attributes, visit, tag);
        const childExprs = transformChildren(children, visit);
        let childrenValue = null;
        if (childExprs.length > 0) {
          const arr = factory.createArrayLiteralExpression(childExprs, false);
          childrenValue = tag === "Show" ? wrapGetter(factory, arr) : arr;
        }
        const callProps = childrenValue
          ? factory.createObjectLiteralExpression(
              [
                ...propsObj.properties,
                factory.createPropertyAssignment(
                  factory.createIdentifier("children"),
                  childrenValue
                ),
              ],
              false
            )
          : propsObj;

        return factory.createCallExpression(
          factory.createIdentifier(tag),
          undefined,
          [callProps]
        );
      }

      const visit = (node) => {
        if (ts.isJsxElement(node)) {
          return transformJsx(
            node.openingElement.tagName,
            node.openingElement.attributes,
            node.children,
            visit
          );
        }
        if (ts.isJsxSelfClosingElement(node)) {
          return transformJsx(node.tagName, node.attributes, [], visit);
        }
        if (ts.isJsxFragment(node)) {
          return factory.createArrayLiteralExpression(
            transformChildren(node.children, visit),
            false
          );
        }
        return ts.visitEachChild(node, visit, context);
      };

      const statements = [];
      for (const stmt of sourceFile.statements) {
        if (
          ts.isFunctionDeclaration(stmt) &&
          stmt.modifiers?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword) &&
          stmt.name
        ) {
          defaultExportName = stmt.name.text;
        }
        statements.push(ts.visitNode(stmt, visit));
      }

      const shouldMount = options.autoMount && defaultExportName !== null;
      const specifiers = ["view", "text", "input", "image"]
        .filter((name) => used.has(name))
        .map((name) =>
          factory.createImportSpecifier(
            false,
            factory.createIdentifier(name),
            factory.createIdentifier(`__apus_${name}`)
          )
        );
      if (shouldMount) {
        specifiers.push(
          factory.createImportSpecifier(
            false,
            factory.createIdentifier("mount"),
            factory.createIdentifier("__apus_mount")
          )
        );
      }

      const finalStatements = [];
      if (specifiers.length > 0) {
        finalStatements.push(
          factory.createImportDeclaration(
            undefined,
            factory.createImportClause(false, undefined, factory.createNamedImports(specifiers)),
            factory.createStringLiteral("@apus/runtime")
          )
        );
      }
      finalStatements.push(...statements);
      if (shouldMount) {
        finalStatements.push(
          factory.createExpressionStatement(
            factory.createCallExpression(
              factory.createIdentifier("__apus_mount"),
              undefined,
              [factory.createIdentifier(defaultExportName)]
            )
          )
        );
      }

      return factory.updateSourceFile(sourceFile, finalStatements);
    };
  };
}

const ENVIRONMENT_DIAGNOSTIC_CODES = new Set([2317, 2318, 2319, 2320, 6053]);

function toDiagnostic(diagnostic) {
  const message = ts.flattenDiagnosticMessageText(diagnostic.messageText, "\n");
  if (diagnostic.file && typeof diagnostic.start === "number") {
    const pos = diagnostic.file.getLineAndCharacterOfPosition(diagnostic.start);
    return {
      code: diagnostic.code,
      message,
      line: pos.line + 1,
      column: pos.character + 1,
    };
  }
  return { code: diagnostic.code, message, line: 0, column: 0 };
}

function compareCodes(a, b) {
  if (typeof a === "number" && typeof b === "number") return a - b;
  const sa = String(a);
  const sb = String(b);
  return sa < sb ? -1 : sa > sb ? 1 : 0;
}

function dedupeDiagnostics(diagnostics) {
  const unique = new Map();
  for (const d of diagnostics) {
    const key = `${d.line}:${d.column}:${d.code}:${d.message}`;
    if (!unique.has(key)) unique.set(key, d);
  }
  return [...unique.values()].sort(
    (a, b) => a.line - b.line || a.column - b.column || compareCodes(a.code, b.code)
  );
}

function positionAt(sourceFile, node) {
  const pos = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile));
  return { line: pos.line + 1, column: pos.character + 1 };
}

function validateStyleAttribute(sourceFile, attr, diagnostics) {
  const report = (key, node) => {
    diagnostics.push({
      code: "APUS_STYLE_UNKNOWN",
      message: `unknown style property \`${key}\``,
      ...positionAt(sourceFile, node),
    });
  };
  const initializer = attr.initializer;
  if (!initializer) return;
  if (ts.isStringLiteral(initializer)) {
    for (const part of initializer.text.split(";")) {
      const colon = part.indexOf(":");
      if (colon === -1) continue;
      const key = part.slice(0, colon).trim();
      if (key && !STYLE_PROPERTIES.has(key)) {
        report(key, attr);
      }
    }
    return;
  }
  if (
    !ts.isJsxExpression(initializer) ||
    !initializer.expression ||
    !ts.isObjectLiteralExpression(initializer.expression)
  ) {
    return;
  }
  for (const property of initializer.expression.properties) {
    if (!ts.isPropertyAssignment(property) && !ts.isShorthandPropertyAssignment(property)) {
      continue;
    }
    const nameNode = property.name;
    if (!nameNode || ts.isComputedPropertyName(nameNode)) continue;
    const key =
      ts.isIdentifier(nameNode) ||
      ts.isStringLiteralLike(nameNode) ||
      ts.isNumericLiteral(nameNode)
        ? nameNode.text
        : null;
    if (key === null || STYLE_PROPERTIES.has(key)) continue;
    report(key, nameNode);
  }
}

function validateStyles(source, filename) {
  const sourceFile = ts.createSourceFile(
    filename,
    source,
    ts.ScriptTarget.ES2022,
    true,
    ts.ScriptKind.TSX
  );
  const diagnostics = [];
  const visit = (node) => {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      for (const attr of node.attributes.properties) {
        if (ts.isJsxAttribute(attr) && attr.name.getText(sourceFile) === "style") {
          validateStyleAttribute(sourceFile, attr, diagnostics);
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return diagnostics;
}

function samePath(a, b) {
  const ra = resolve(a);
  const rb = resolve(b);
  return ts.sys.useCaseSensitiveFileNames ? ra === rb : ra.toLowerCase() === rb.toLowerCase();
}

function typeCheck(source, filename) {
  const sourcePath = resolve(filename);
  const options = TYPE_CHECK_OPTIONS;
  const host = ts.createCompilerHost(options);
  const defaultGetSourceFile = host.getSourceFile.bind(host);
  const defaultFileExists = host.fileExists.bind(host);
  const defaultReadFile = host.readFile.bind(host);
  const virtualSource = (fileName) => {
    if (samePath(fileName, sourcePath)) {
      return { text: source, kind: ts.ScriptKind.TSX };
    }
    if (samePath(fileName, JSX_SHIM_PATH)) {
      return { text: JSX_SHIM_SOURCE, kind: ts.ScriptKind.TS };
    }
    return null;
  };

  host.fileExists = (fileName) => virtualSource(fileName) !== null || defaultFileExists(fileName);
  host.readFile = (fileName) => {
    const virtual = virtualSource(fileName);
    return virtual ? virtual.text : defaultReadFile(fileName);
  };
  host.getSourceFile = (fileName, languageVersion, onError, shouldCreateNewSourceFile) => {
    const virtual = virtualSource(fileName);
    if (virtual) {
      return ts.createSourceFile(fileName, virtual.text, languageVersion, true, virtual.kind);
    }
    return defaultGetSourceFile(fileName, languageVersion, onError, shouldCreateNewSourceFile);
  };
  host.resolveModuleNames = (moduleNames, containingFile) =>
    moduleNames.map((name) => {
      if (name === "@apus/runtime") {
        return {
          resolvedFileName: RUNTIME_TYPES,
          extension: ts.Extension.Dts,
          isExternalLibraryImport: false,
        };
      }
      return ts.resolveModuleName(name, containingFile, options, host).resolvedModule;
    });

  const program = ts.createProgram({
    rootNames: [sourcePath, JSX_SHIM_PATH],
    options,
    host,
  });
  const sourceFile = program.getSourceFile(sourcePath);
  const raw = [
    ...program.getOptionsDiagnostics(),
    ...program.getGlobalDiagnostics(),
    ...(sourceFile ? program.getSyntacticDiagnostics(sourceFile) : []),
    ...(sourceFile ? program.getSemanticDiagnostics(sourceFile) : []),
  ];

  return raw
    .filter((diagnostic) => {
      if (sourceFile && diagnostic.file === sourceFile) return true;
      if (ENVIRONMENT_DIAGNOSTIC_CODES.has(diagnostic.code)) return false;
      return diagnostic.file == null;
    })
    .map(toDiagnostic);
}

export function compileTsx(source, { filename = "app.tsx", autoMount = true } = {}) {
  const result = ts.transpileModule(source, {
    fileName: filename,
    reportDiagnostics: true,
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.Preserve,
      sourceMap: true,
    },
    transformers: {
      before: [createApusTransformer({ autoMount })],
    },
  });

  const styleDiagnostics = validateStyles(source, filename);
  const stylePositions = new Set(
    styleDiagnostics.map((d) => `${d.line}:${d.column}`)
  );
  const typeDiagnostics = typeCheck(source, filename).filter(
    (d) => !(d.code === 2353 && stylePositions.has(`${d.line}:${d.column}`))
  );
  const diagnostics = dedupeDiagnostics([
    ...typeDiagnostics,
    ...styleDiagnostics,
    ...(result.diagnostics ?? []).map(toDiagnostic),
  ]);

  return {
    code: result.outputText,
    map: result.sourceMapText ?? null,
    diagnostics,
  };
}
