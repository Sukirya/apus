import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, isAbsolute, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { compileClassString } from "./tailwind.mjs";

const REMOVED_INTRINSICS = {
  view: "View",
  text: "Text",
  input: "Input",
  image: "Image",
  img: "Image",
};

const RUNTIME_TAGS = new Set(["View", "ScrollView", "Portal", "Text", "Input", "Image", "Show", "For"]);

const APUS_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const BASE_PACKAGE_ROOT = resolve(APUS_ROOT, "packages", "apus-base");
const BASE_ENTRY = resolve(BASE_PACKAGE_ROOT, "src", "index.tsx");
const MODULE_SUFFIXES = ["", ".tsx", ".ts", ".js", ".mjs", "/index.tsx", "/index.ts", "/index.js"];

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
  interface IntrinsicElements {}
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
    expr.kind === ts.SyntaxKind.NullKeyword ||
    expr.kind === ts.SyntaxKind.UndefinedKeyword
  );
}

function normalizeJsxText(raw) {
  return raw.replace(/\s+/g, " ").trim();
}

function wrapGetterFn(factory, expr) {
  return factory.createArrowFunction(
    undefined,
    undefined,
    [],
    undefined,
    factory.createToken(ts.SyntaxKind.EqualsGreaterThanToken),
    expr
  );
}

function createPropName(factory, name) {
  return /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(name)
    ? factory.createIdentifier(name)
    : factory.createStringLiteral(name);
}

function createGetterProp(factory, name, expr) {
  return factory.createGetAccessorDeclaration(
    undefined,
    createPropName(factory, name),
    [],
    undefined,
    factory.createBlock([factory.createReturnStatement(expr)], false)
  );
}

function tagNameToExpr(factory, tagName) {
  if (ts.isIdentifier(tagName)) {
    return factory.createIdentifier(tagName.text);
  }
  if (ts.isPropertyAccessExpression(tagName)) {
    return factory.createPropertyAccessExpression(
      tagNameToExpr(factory, tagName.expression),
      factory.createIdentifier(tagName.name.text)
    );
  }
  return factory.createIdentifier(tagName.getText());
}

function containsJsx(node) {
  if (!node) return false;
  let found = false;
  const walk = (n) => {
    if (found) return;
    if (ts.isJsxElement(n) || ts.isJsxSelfClosingElement(n) || ts.isJsxFragment(n)) {
      found = true;
      return;
    }
    ts.forEachChild(n, walk);
  };
  walk(node);
  return found;
}

function extractKnownTokens(sourceFile) {
  const tokens = new Set();
  const walk = (node) => {
    if (
      ts.isCallExpression(node) &&
      ts.isIdentifier(node.expression) &&
      node.expression.text === "defineTheme" &&
      node.arguments.length >= 1 &&
      ts.isObjectLiteralExpression(node.arguments[0])
    ) {
      for (const prop of node.arguments[0].properties) {
        if (!ts.isPropertyAssignment(prop) && !ts.isShorthandPropertyAssignment(prop)) continue;
        const name = prop.name;
        if (ts.isIdentifier(name) || ts.isStringLiteralLike(name)) {
          tokens.add(name.text.replace(/^--/, ""));
        }
      }
    }
    ts.forEachChild(node, walk);
  };
  walk(sourceFile);
  return tokens;
}

function classSpecToAst(factory, compiled) {
  const baseArr = factory.createArrayLiteralExpression(
    compiled.base.map(([k, v]) =>
      factory.createArrayLiteralExpression(
        [factory.createStringLiteral(k), factory.createStringLiteral(v)],
        false
      )
    ),
    false
  );
  const variantsArr = factory.createArrayLiteralExpression(
    compiled.variants.map(([conds, k, v]) =>
      factory.createArrayLiteralExpression(
        [
          factory.createArrayLiteralExpression(
            conds.map((c) => factory.createStringLiteral(c)),
            false
          ),
          factory.createStringLiteral(k),
          factory.createStringLiteral(v),
        ],
        false
      )
    ),
    false
  );
  const props = [
    factory.createPropertyAssignment(factory.createIdentifier("b"), baseArr),
    factory.createPropertyAssignment(factory.createIdentifier("v"), variantsArr),
  ];
  if (compiled.isGroup) {
    props.push(
      factory.createPropertyAssignment(factory.createIdentifier("g"), factory.createNumericLiteral(1))
    );
  }
  return factory.createObjectLiteralExpression(props, false);
}

function transformClassValueExpr(factory, expr, visit, knownTokens) {
  if (ts.isStringLiteralLike(expr)) {
    const compiled = compileClassString(expr.text, { knownTokens });
    return { node: classSpecToAst(factory, compiled), isStatic: true };
  }
  if (ts.isParenthesizedExpression(expr)) {
    const inner = transformClassValueExpr(factory, expr.expression, visit, knownTokens);
    return { node: factory.createParenthesizedExpression(inner.node), isStatic: inner.isStatic };
  }
  if (ts.isArrayLiteralExpression(expr)) {
    let allStatic = true;
    const elements = expr.elements.map((el) => {
      if (ts.isSpreadElement(el)) {
        allStatic = false;
        return factory.createSpreadElement(visit(el.expression));
      }
      const res = transformClassValueExpr(factory, el, visit, knownTokens);
      if (!res.isStatic) allStatic = false;
      return res.node;
    });
    return { node: factory.createArrayLiteralExpression(elements, false), isStatic: allStatic };
  }
  if (ts.isConditionalExpression(expr)) {
    const cond = visit(expr.condition);
    const whenTrue = transformClassValueExpr(factory, expr.whenTrue, visit, knownTokens);
    const whenFalse = transformClassValueExpr(factory, expr.whenFalse, visit, knownTokens);
    return {
      node: factory.createConditionalExpression(
        cond,
        expr.questionToken,
        whenTrue.node,
        expr.colonToken,
        whenFalse.node
      ),
      isStatic: false,
    };
  }
  if (
    ts.isBinaryExpression(expr) &&
    (expr.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken ||
      expr.operatorToken.kind === ts.SyntaxKind.BarBarToken ||
      expr.operatorToken.kind === ts.SyntaxKind.QuestionQuestionToken)
  ) {
    const left =
      expr.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken
        ? visit(expr.left)
        : transformClassValueExpr(factory, expr.left, visit, knownTokens).node;
    const right = transformClassValueExpr(factory, expr.right, visit, knownTokens).node;
    return {
      node: factory.createBinaryExpression(left, expr.operatorToken, right),
      isStatic: false,
    };
  }
  if (isStaticExpr(expr)) {
    return { node: expr, isStatic: true };
  }
  return { node: visit(expr), isStatic: false };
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
    return { expr: factory.createStringLiteral(""), dynamic: false };
  }

  if (!hasDynamic) {
    return { expr: factory.createStringLiteral(parts.map((p) => p.value).join(" ")), dynamic: false };
  }

  let expr;
  if (parts.length === 1 && parts[0].dynamic) {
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

  return { expr, dynamic: true };
}

function collectPatternNames(pattern, out) {
  if (ts.isIdentifier(pattern)) {
    out.add(pattern.text);
  } else if (ts.isObjectBindingPattern(pattern) || ts.isArrayBindingPattern(pattern)) {
    for (const el of pattern.elements) {
      if (ts.isBindingElement(el)) collectPatternNames(el.name, out);
    }
  }
}

function collectBlockDecls(statements, out) {
  for (const stmt of statements) {
    if (ts.isVariableStatement(stmt)) {
      for (const decl of stmt.declarationList.declarations) {
        collectPatternNames(decl.name, out);
      }
    } else if (ts.isFunctionDeclaration(stmt) && stmt.name) {
      out.add(stmt.name.text);
    } else if (ts.isClassDeclaration(stmt) && stmt.name) {
      out.add(stmt.name.text);
    }
  }
}

function rewritePropsDestructuring(factory, context, fnNode, used) {
  if (!fnNode.parameters || fnNode.parameters.length === 0 || !fnNode.body) return null;
  const firstParam = fnNode.parameters[0];
  if (!ts.isObjectBindingPattern(firstParam.name)) return null;
  if (!containsJsx(fnNode.body)) return null;

  const bindings = new Map();
  let restName = null;
  const pickedKeys = [];

  for (const el of firstParam.name.elements) {
    if (el.dotDotDotToken) {
      if (ts.isIdentifier(el.name)) restName = el.name.text;
      else return null;
      continue;
    }
    if (!ts.isIdentifier(el.name)) return null;
    const localName = el.name.text;
    let propKey = localName;
    if (el.propertyName) {
      if (ts.isIdentifier(el.propertyName) || ts.isStringLiteralLike(el.propertyName)) {
        propKey = el.propertyName.text;
      } else {
        return null;
      }
    }
    pickedKeys.push(propKey);
    bindings.set(localName, { propKey, initializer: el.initializer });
  }

  if (bindings.size === 0 && !restName) return null;

  const propsIdent = factory.createIdentifier("__apus_props");
  const makePropRead = (binding) => {
    const access = /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(binding.propKey)
      ? factory.createPropertyAccessExpression(propsIdent, factory.createIdentifier(binding.propKey))
      : factory.createElementAccessExpression(propsIdent, factory.createStringLiteral(binding.propKey));
    if (!binding.initializer) return access;
    return factory.createParenthesizedExpression(
      factory.createConditionalExpression(
        factory.createBinaryExpression(
          access,
          ts.SyntaxKind.ExclamationEqualsEqualsToken,
          factory.createIdentifier("undefined")
        ),
        factory.createToken(ts.SyntaxKind.QuestionToken),
        access,
        factory.createToken(ts.SyntaxKind.ColonToken),
        binding.initializer
      )
    );
  };

  const replaceInNode = (node, shadowed) => {
    if (ts.isBlock(node)) {
      const nextShadowed = new Set(shadowed);
      collectBlockDecls(node.statements, nextShadowed);
      return ts.visitEachChild(node, (child) => replaceInNode(child, nextShadowed), context);
    }

    if (
      ts.isFunctionDeclaration(node) ||
      ts.isFunctionExpression(node) ||
      ts.isArrowFunction(node) ||
      ts.isMethodDeclaration(node)
    ) {
      const nextShadowed = new Set(shadowed);
      if (node.name && ts.isIdentifier(node.name)) nextShadowed.add(node.name.text);
      for (const p of node.parameters) collectPatternNames(p.name, nextShadowed);
      return ts.visitEachChild(node, (child) => replaceInNode(child, nextShadowed), context);
    }

    if (ts.isCatchClause(node) && node.variableDeclaration) {
      const nextShadowed = new Set(shadowed);
      collectPatternNames(node.variableDeclaration.name, nextShadowed);
      return ts.visitEachChild(node, (child) => replaceInNode(child, nextShadowed), context);
    }

    if (ts.isForStatement(node) || ts.isForInStatement(node) || ts.isForOfStatement(node)) {
      const nextShadowed = new Set(shadowed);
      if (node.initializer && ts.isVariableDeclarationList(node.initializer)) {
        for (const decl of node.initializer.declarations) collectPatternNames(decl.name, nextShadowed);
      }
      return ts.visitEachChild(node, (child) => replaceInNode(child, nextShadowed), context);
    }

    if (ts.isVariableDeclaration(node)) {
      return factory.updateVariableDeclaration(
        node,
        node.name,
        node.exclamationToken,
        node.type,
        node.initializer ? replaceInNode(node.initializer, shadowed) : undefined
      );
    }

    if (ts.isPropertyAccessExpression(node)) {
      return factory.updatePropertyAccessExpression(
        node,
        replaceInNode(node.expression, shadowed),
        node.name
      );
    }

    if (ts.isPropertyAssignment(node)) {
      const name = ts.isComputedPropertyName(node.name)
        ? factory.updateComputedPropertyName(node.name, replaceInNode(node.name.expression, shadowed))
        : node.name;
      return factory.updatePropertyAssignment(node, name, replaceInNode(node.initializer, shadowed));
    }

    if (ts.isShorthandPropertyAssignment(node)) {
      const name = node.name.text;
      if (bindings.has(name) && !shadowed.has(name)) {
        return factory.createPropertyAssignment(
          factory.createIdentifier(name),
          makePropRead(bindings.get(name))
        );
      }
      return node;
    }

    if (ts.isJsxAttribute(node)) {
      return factory.updateJsxAttribute(
        node,
        node.name,
        node.initializer ? replaceInNode(node.initializer, shadowed) : undefined
      );
    }

    if (ts.isJsxOpeningElement(node)) {
      return factory.updateJsxOpeningElement(
        node,
        node.tagName,
        node.typeArguments,
        replaceInNode(node.attributes, shadowed)
      );
    }

    if (ts.isJsxSelfClosingElement(node)) {
      return factory.updateJsxSelfClosingElement(
        node,
        node.tagName,
        node.typeArguments,
        replaceInNode(node.attributes, shadowed)
      );
    }

    if (ts.isTypeNode(node)) {
      return node;
    }

    if (ts.isIdentifier(node)) {
      const name = node.text;
      if (bindings.has(name) && !shadowed.has(name)) {
        return makePropRead(bindings.get(name));
      }
      return node;
    }

    return ts.visitEachChild(node, (child) => replaceInNode(child, shadowed), context);
  };

  const initialShadowed = new Set();
  for (let i = 1; i < fnNode.parameters.length; i++) {
    collectPatternNames(fnNode.parameters[i].name, initialShadowed);
  }
  if (ts.isBlock(fnNode.body)) {
    collectBlockDecls(fnNode.body.statements, initialShadowed);
  }

  let newBody = replaceInNode(fnNode.body, initialShadowed);
  if (restName) {
    used.add("splitProps");
    const splitStmt = factory.createVariableStatement(
      undefined,
      factory.createVariableDeclarationList(
        [
          factory.createVariableDeclaration(
            factory.createArrayBindingPattern([
              factory.createOmittedExpression(),
              factory.createBindingElement(undefined, undefined, factory.createIdentifier(restName)),
            ]),
            undefined,
            undefined,
            factory.createCallExpression(
              factory.createIdentifier("__apus_splitProps"),
              undefined,
              [
                propsIdent,
                factory.createArrayLiteralExpression(
                  pickedKeys.map((k) => factory.createStringLiteral(k)),
                  false
                ),
              ]
            )
          ),
        ],
        ts.NodeFlags.Const
      )
    );
    if (ts.isBlock(newBody)) {
      newBody = factory.updateBlock(newBody, [splitStmt, ...newBody.statements]);
    } else {
      newBody = factory.createBlock([splitStmt, factory.createReturnStatement(newBody)], true);
    }
  }

  const newFirstParam = factory.updateParameterDeclaration(
    firstParam,
    firstParam.modifiers,
    firstParam.dotDotDotToken,
    propsIdent,
    firstParam.questionToken,
    firstParam.type,
    firstParam.initializer
  );
  const newParams = [newFirstParam, ...fnNode.parameters.slice(1)];

  if (ts.isFunctionDeclaration(fnNode)) {
    return factory.updateFunctionDeclaration(
      fnNode,
      fnNode.modifiers,
      fnNode.asteriskToken,
      fnNode.name,
      fnNode.typeParameters,
      newParams,
      fnNode.type,
      newBody
    );
  }
  if (ts.isArrowFunction(fnNode)) {
    return factory.updateArrowFunction(
      fnNode,
      fnNode.modifiers,
      fnNode.typeParameters,
      newParams,
      fnNode.type,
      fnNode.equalsGreaterThanToken,
      newBody
    );
  }
  return factory.updateFunctionExpression(
    fnNode,
    fnNode.modifiers,
    fnNode.asteriskToken,
    fnNode.name,
    fnNode.typeParameters,
    newParams,
    fnNode.type,
    newBody
  );
}

function findImportedSignalName(sourceFile) {
  for (const stmt of sourceFile.statements) {
    if (!ts.isImportDeclaration(stmt) || !ts.isStringLiteral(stmt.moduleSpecifier)) continue;
    if (stmt.moduleSpecifier.text !== "@apus/runtime") continue;
    const named = stmt.importClause?.namedBindings;
    if (!named || !ts.isNamedImports(named)) continue;
    for (const el of named.elements) {
      const imported = el.propertyName ? el.propertyName.text : el.name.text;
      if (imported === "signal") return el.name.text;
    }
  }
  return null;
}

function instrumentHmrSignalsInStatements(factory, statements, scopeName, signalIdentName, used) {
  const counts = new Map();
  return statements.map((stmt) => {
    if (!ts.isVariableStatement(stmt)) return stmt;
    let changed = false;
    const decls = stmt.declarationList.declarations.map((decl) => {
      if (
        ts.isIdentifier(decl.name) &&
        decl.initializer &&
        ts.isCallExpression(decl.initializer) &&
        ts.isIdentifier(decl.initializer.expression) &&
        decl.initializer.expression.text === signalIdentName &&
        decl.initializer.arguments.length === 1
      ) {
        const varName = decl.name.text;
        const idx = counts.get(varName) ?? 0;
        counts.set(varName, idx + 1);
        const key = `${scopeName}:${varName}#${idx}`;
        used.add("__hmrSignal");
        changed = true;
        const call = factory.createCallExpression(
          factory.createIdentifier("__apus___hmrSignal"),
          decl.initializer.typeArguments,
          [factory.createStringLiteral(key), decl.initializer.arguments[0]]
        );
        return factory.updateVariableDeclaration(
          decl,
          decl.name,
          decl.exclamationToken,
          decl.type,
          call
        );
      }
      return decl;
    });
    if (!changed) return stmt;
    return factory.updateVariableStatement(
      stmt,
      stmt.modifiers,
      factory.updateVariableDeclarationList(stmt.declarationList, decls)
    );
  });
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
      const knownTokens = extractKnownTokens(sourceFile);
      const signalIdentName = options.hmr ? findImportedSignalName(sourceFile) : null;
      const moduleScope = options.scope ?? "module";
      let defaultExportName = null;

      function transformChildExpr(expr, visit) {
        if (
          ts.isBinaryExpression(expr) &&
          expr.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken &&
          containsJsx(expr.right)
        ) {
          used.add("Show");
          return runtimeCall("Show", [
            factory.createObjectLiteralExpression(
              [
                createGetterProp(factory, "when", visit(expr.left)),
                factory.createPropertyAssignment(
                  factory.createIdentifier("children"),
                  wrapGetterFn(
                    factory,
                    factory.createArrayLiteralExpression([visit(expr.right)], false)
                  )
                ),
              ],
              false
            ),
          ]);
        }

        if (
          ts.isConditionalExpression(expr) &&
          (containsJsx(expr.whenTrue) || containsJsx(expr.whenFalse))
        ) {
          used.add("Show");
          return runtimeCall("Show", [
            factory.createObjectLiteralExpression(
              [
                createGetterProp(factory, "when", visit(expr.condition)),
                factory.createPropertyAssignment(
                  factory.createIdentifier("children"),
                  wrapGetterFn(
                    factory,
                    factory.createArrayLiteralExpression([visit(expr.whenTrue)], false)
                  )
                ),
                factory.createPropertyAssignment(
                  factory.createIdentifier("fallback"),
                  wrapGetterFn(
                    factory,
                    factory.createArrayLiteralExpression([visit(expr.whenFalse)], false)
                  )
                ),
              ],
              false
            ),
          ]);
        }

        return visit(expr);
      }

      function transformChildren(children, visit) {
        const out = [];
        for (const child of children) {
          if (ts.isJsxText(child)) {
            const cleaned = normalizeJsxText(child.getText());
            if (cleaned.length > 0) {
              used.add("Text");
              out.push(
                runtimeCall("Text", [
                  factory.createObjectLiteralExpression(
                    [
                      factory.createPropertyAssignment(
                        factory.createIdentifier("children"),
                        factory.createStringLiteral(cleaned)
                      ),
                    ],
                    false
                  ),
                ])
              );
            }
          } else if (
            ts.isJsxElement(child) ||
            ts.isJsxSelfClosingElement(child) ||
            ts.isJsxFragment(child)
          ) {
            out.push(visit(child));
          } else if (ts.isJsxExpression(child) && child.expression) {
            out.push(transformChildExpr(child.expression, visit));
          }
        }
        return out;
      }

      function buildPropsExpr(attributes, extraProps, tagText, visit) {
        const chunks = [];
        let currentProps = [];
        let hasSpread = false;

        const flushCurrent = () => {
          if (currentProps.length > 0) {
            chunks.push(factory.createObjectLiteralExpression(currentProps, false));
            currentProps = [];
          }
        };

        for (const attr of attributes.properties) {
          if (ts.isJsxSpreadAttribute(attr)) {
            hasSpread = true;
            flushCurrent();
            chunks.push(visit(attr.expression));
            continue;
          }

          const name = attr.name.getText();
          const propName = createPropName(factory, name);

          if (!attr.initializer) {
            currentProps.push(factory.createPropertyAssignment(propName, factory.createTrue()));
            continue;
          }

          if (name === "class") {
            if (ts.isStringLiteral(attr.initializer)) {
              const compiled = compileClassString(attr.initializer.text, { knownTokens });
              currentProps.push(
                factory.createPropertyAssignment(propName, classSpecToAst(factory, compiled))
              );
              continue;
            }
            if (ts.isJsxExpression(attr.initializer) && attr.initializer.expression) {
              const res = transformClassValueExpr(
                factory,
                attr.initializer.expression,
                visit,
                knownTokens
              );
              if (res.isStatic) {
                currentProps.push(factory.createPropertyAssignment(propName, res.node));
              } else {
                currentProps.push(createGetterProp(factory, name, res.node));
              }
              continue;
            }
            continue;
          }

          if (ts.isStringLiteral(attr.initializer)) {
            currentProps.push(
              factory.createPropertyAssignment(
                propName,
                factory.createStringLiteral(attr.initializer.text)
              )
            );
            continue;
          }

          if (!ts.isJsxExpression(attr.initializer) || !attr.initializer.expression) {
            continue;
          }

          const inner = visit(attr.initializer.expression);

          if (tagText === "Show" && name === "fallback") {
            const val = ts.isArrowFunction(inner) ? inner : wrapGetterFn(factory, inner);
            currentProps.push(factory.createPropertyAssignment(propName, val));
            continue;
          }

          const isEvent = /^on[A-Z]/.test(name);
          const isStaticOrFn =
            isEvent ||
            (tagText === "For" && name === "key") ||
            isStaticExpr(inner) ||
            ts.isArrowFunction(inner) ||
            ts.isFunctionExpression(inner);

          if (isStaticOrFn) {
            currentProps.push(factory.createPropertyAssignment(propName, inner));
          } else {
            currentProps.push(createGetterProp(factory, name, inner));
          }
        }

        for (const extra of extraProps) {
          currentProps.push(extra);
        }

        if (!hasSpread) {
          return factory.createObjectLiteralExpression(currentProps, false);
        }

        flushCurrent();
        used.add("mergeProps");
        return runtimeCall("mergeProps", chunks);
      }

      function transformJsx(tagNameNode, attributes, children, visit) {
        const tagText = tagNameNode.getText();
        const extraProps = [];

        if (tagText === "Text") {
          const textContent = buildTextContentExpr(factory, children, visit);
          if (textContent.dynamic) {
            extraProps.push(createGetterProp(factory, "children", textContent.expr));
          } else if (children.length > 0) {
            extraProps.push(
              factory.createPropertyAssignment(
                factory.createIdentifier("children"),
                textContent.expr
              )
            );
          }
        } else if (tagText === "For") {
          const childExprs = transformChildren(children, visit);
          if (childExprs.length === 1) {
            extraProps.push(
              factory.createPropertyAssignment(factory.createIdentifier("children"), childExprs[0])
            );
          } else if (childExprs.length > 1) {
            extraProps.push(
              factory.createPropertyAssignment(
                factory.createIdentifier("children"),
                factory.createArrayLiteralExpression(childExprs, false)
              )
            );
          }
        } else {
          const childExprs = transformChildren(children, visit);
          if (childExprs.length > 0) {
            const arr = factory.createArrayLiteralExpression(childExprs, false);
            const rootTag = tagText.split(".")[0];
            const customComponent = !RUNTIME_TAGS.has(tagText) && /^[A-Z]/.test(rootTag);
            const lazy = tagText === "Show" || tagText.endsWith(".Provider") || customComponent;
            extraProps.push(
              factory.createPropertyAssignment(
                factory.createIdentifier("children"),
                lazy ? wrapGetterFn(factory, arr) : arr
              )
            );
          }
        }

        const propsExpr = buildPropsExpr(attributes, extraProps, tagText, visit);
        return factory.createCallExpression(tagNameToExpr(factory, tagNameNode), undefined, [
          propsExpr,
        ]);
      }

      const visit = (node) => {
        if (
          ts.isFunctionDeclaration(node) ||
          ts.isArrowFunction(node) ||
          ts.isFunctionExpression(node)
        ) {
          const rewritten = rewritePropsDestructuring(factory, context, node, used);
          if (rewritten) {
            return ts.visitEachChild(rewritten, visit, context);
          }
        }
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

      let inputStatements = Array.from(sourceFile.statements);
      if (signalIdentName) {
        inputStatements = instrumentHmrSignalsInStatements(
          factory,
          inputStatements,
          moduleScope,
          signalIdentName,
          used
        );
      }

      const statements = [];
      for (let stmt of inputStatements) {
        if (
          ts.isFunctionDeclaration(stmt) &&
          stmt.modifiers?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword) &&
          stmt.name
        ) {
          defaultExportName = stmt.name.text;
          if (signalIdentName && stmt.body) {
            const rootScope = options.scope ? `${options.scope}:${stmt.name.text}` : stmt.name.text;
            const nextBodyStmts = instrumentHmrSignalsInStatements(
              factory,
              Array.from(stmt.body.statements),
              rootScope,
              signalIdentName,
              used
            );
            stmt = factory.updateFunctionDeclaration(
              stmt,
              stmt.modifiers,
              stmt.asteriskToken,
              stmt.name,
              stmt.typeParameters,
              stmt.parameters,
              stmt.type,
              factory.updateBlock(stmt.body, nextBodyStmts)
            );
          }
        }
        statements.push(ts.visitNode(stmt, visit));
      }

      const shouldMount = options.autoMount && defaultExportName !== null;
      const specifiers = ["Text", "Show", "splitProps", "mergeProps", "__hmrSignal"]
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
    const key = `${d.file ?? ""}:${d.line}:${d.column}:${d.code}:${d.message}`;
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

function validateClassExpr(sourceFile, expr, knownTokens, diagnostics) {
  if (ts.isStringLiteralLike(expr)) {
    const { errors } = compileClassString(expr.text, { knownTokens });
    for (const err of errors) {
      diagnostics.push({
        code: err.code,
        message: err.message,
        ...positionAt(sourceFile, expr),
      });
    }
    return;
  }
  if (ts.isParenthesizedExpression(expr)) {
    validateClassExpr(sourceFile, expr.expression, knownTokens, diagnostics);
    return;
  }
  if (ts.isArrayLiteralExpression(expr)) {
    for (const el of expr.elements) {
      if (!ts.isSpreadElement(el)) validateClassExpr(sourceFile, el, knownTokens, diagnostics);
    }
    return;
  }
  if (ts.isConditionalExpression(expr)) {
    validateClassExpr(sourceFile, expr.whenTrue, knownTokens, diagnostics);
    validateClassExpr(sourceFile, expr.whenFalse, knownTokens, diagnostics);
    return;
  }
  if (
    ts.isBinaryExpression(expr) &&
    (expr.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken ||
      expr.operatorToken.kind === ts.SyntaxKind.BarBarToken ||
      expr.operatorToken.kind === ts.SyntaxKind.QuestionQuestionToken)
  ) {
    if (expr.operatorToken.kind !== ts.SyntaxKind.AmpersandAmpersandToken) {
      validateClassExpr(sourceFile, expr.left, knownTokens, diagnostics);
    }
    validateClassExpr(sourceFile, expr.right, knownTokens, diagnostics);
  }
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

function validateApusSyntax(source, filename) {
  const sourceFile = ts.createSourceFile(
    filename,
    source,
    ts.ScriptTarget.ES2022,
    true,
    ts.ScriptKind.TSX
  );
  const knownTokens = extractKnownTokens(sourceFile);
  const diagnostics = [];
  const visit = (node) => {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tag = node.tagName.getText(sourceFile);
      if (REMOVED_INTRINSICS[tag]) {
        diagnostics.push({
          code: "APUS_INTRINSIC_REMOVED",
          message: `use \`<${REMOVED_INTRINSICS[tag]}>\` imported from "@apus/runtime" instead of \`<${tag}>\``,
          ...positionAt(sourceFile, node.tagName),
        });
      }
      for (const attr of node.attributes.properties) {
        if (!ts.isJsxAttribute(attr)) continue;
        const attrName = attr.name.getText(sourceFile);
        if (attrName === "style") {
          validateStyleAttribute(sourceFile, attr, diagnostics);
        } else if (attrName === "class" && attr.initializer) {
          if (ts.isStringLiteral(attr.initializer)) {
            validateClassExpr(sourceFile, attr.initializer, knownTokens, diagnostics);
          } else if (ts.isJsxExpression(attr.initializer) && attr.initializer.expression) {
            validateClassExpr(sourceFile, attr.initializer.expression, knownTokens, diagnostics);
          }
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

function resolveFileCandidate(base) {
  for (const suffix of MODULE_SUFFIXES) {
    const candidate = `${base}${suffix}`;
    if (existsSync(candidate) && statSync(candidate).isFile()) return candidate;
  }
  return null;
}

function resolveImportSpecifier(specifier, containingFile) {
  if (specifier === "@apus/runtime") return { external: true, path: null };
  let base = null;
  if (specifier === "@apus/base") {
    base = BASE_ENTRY;
  } else if (specifier.startsWith("@apus/base/")) {
    base = resolve(BASE_PACKAGE_ROOT, "src", specifier.slice("@apus/base/".length));
  } else if (specifier.startsWith(".") || isAbsolute(specifier)) {
    base = resolve(dirname(containingFile), specifier);
  }
  if (!base) return null;
  const resolved = resolveFileCandidate(base);
  return resolved ? { external: false, path: resolved } : null;
}

function moduleIdFor(absPath, entryDir) {
  let rel = relative(entryDir, absPath).replaceAll("\\", "/");
  if (!rel.startsWith(".")) rel = `./${rel}`;
  return rel;
}

function scriptKindFor(filename) {
  if (filename.endsWith(".tsx")) return ts.ScriptKind.TSX;
  if (filename.endsWith(".js")) return ts.ScriptKind.JS;
  return ts.ScriptKind.TS;
}

function extensionFor(filename) {
  if (filename.endsWith(".d.ts")) return ts.Extension.Dts;
  if (filename.endsWith(".tsx")) return ts.Extension.Tsx;
  if (filename.endsWith(".js")) return ts.Extension.Js;
  return ts.Extension.Ts;
}

function collectModuleSpecifiers(sourceFile) {
  const found = [];
  const visit = (node) => {
    if (
      (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) &&
      node.moduleSpecifier &&
      ts.isStringLiteral(node.moduleSpecifier)
    ) {
      const typeOnly = ts.isImportDeclaration(node)
        ? Boolean(node.importClause?.isTypeOnly)
        : Boolean(node.isTypeOnly);
      if (!typeOnly) {
        found.push({ specifier: node.moduleSpecifier.text, node: node.moduleSpecifier });
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return found;
}

const VLQ_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const VLQ_LOOKUP = new Map([...VLQ_CHARS].map((ch, index) => [ch, index]));

function encodeVlq(value) {
  let vlq = value < 0 ? ((-value) << 1) | 1 : value << 1;
  let out = "";
  do {
    let digit = vlq & 31;
    vlq >>>= 5;
    if (vlq > 0) digit |= 32;
    out += VLQ_CHARS[digit];
  } while (vlq > 0);
  return out;
}

function decodeVlq(segment) {
  const out = [];
  let value = 0;
  let shift = 0;
  for (const ch of segment) {
    const digit = VLQ_LOOKUP.get(ch);
    if (digit === undefined) continue;
    const continuation = digit & 32;
    value += (digit & 31) << shift;
    if (continuation) {
      shift += 5;
      continue;
    }
    const negative = value & 1;
    const magnitude = value >>> 1;
    out.push(negative ? -magnitude : magnitude);
    value = 0;
    shift = 0;
  }
  return out;
}

function decodeMappings(mappings) {
  const lines = [];
  let prevSource = 0;
  let prevOrigLine = 0;
  let prevOrigCol = 0;
  for (const lineText of String(mappings || "").split(";")) {
    const segments = [];
    if (lineText.length > 0) {
      let prevGenCol = 0;
      for (const segmentText of lineText.split(",")) {
        if (!segmentText) continue;
        const values = decodeVlq(segmentText);
        if (values.length === 0) continue;
        prevGenCol += values[0];
        if (values.length >= 4) {
          prevSource += values[1];
          prevOrigLine += values[2];
          prevOrigCol += values[3];
          segments.push({ genCol: prevGenCol, origLine: prevOrigLine, origCol: prevOrigCol });
        }
      }
    }
    lines.push(segments);
  }
  return lines;
}

function mapOriginalPosition(esmLines, cjsSegment) {
  const candidates = esmLines[cjsSegment.origLine];
  if (!candidates || candidates.length === 0) return null;
  let chosen = null;
  for (const candidate of candidates) {
    if (candidate.genCol <= cjsSegment.origCol) chosen = candidate;
    else break;
  }
  return chosen ?? candidates[0];
}

function composeModuleMappings(esmMap, cjsMap) {
  const esmLines = decodeMappings(esmMap.mappings);
  const cjsLines = decodeMappings(cjsMap.mappings);
  return cjsLines.map((segments) =>
    segments
      .map((segment) => {
        const original = mapOriginalPosition(esmLines, segment);
        if (!original) return null;
        return { genCol: segment.genCol, origLine: original.origLine, origCol: original.origCol };
      })
      .filter(Boolean)
  );
}

function composeBundleMap(moduleMaps, lineCount, sources, sourcesContent) {
  const byLine = new Map();
  for (const entry of moduleMaps) {
    for (let i = 0; i < entry.lines.length; i++) {
      const segments = entry.lines[i];
      if (segments.length === 0) continue;
      const line = entry.startLine + i;
      if (line >= lineCount) break;
      const target = byLine.get(line) ?? [];
      for (const segment of segments) {
        target.push({
          genCol: segment.genCol,
          source: entry.sourceIndex,
          origLine: segment.origLine,
          origCol: segment.origCol,
        });
      }
      byLine.set(line, target);
    }
  }

  let mappings = "";
  let prevSource = 0;
  let prevOrigLine = 0;
  let prevOrigCol = 0;
  for (let lineIndex = 0; lineIndex < lineCount; lineIndex++) {
    if (lineIndex > 0) mappings += ";";
    const segments = byLine.get(lineIndex);
    if (!segments) continue;
    segments.sort((a, b) => a.genCol - b.genCol);
    let prevGenCol = 0;
    segments.forEach((segment, index) => {
      if (index > 0) mappings += ",";
      mappings +=
        encodeVlq(segment.genCol - prevGenCol) +
        encodeVlq(segment.source - prevSource) +
        encodeVlq(segment.origLine - prevOrigLine) +
        encodeVlq(segment.origCol - prevOrigCol);
      prevGenCol = segment.genCol;
      prevSource = segment.source;
      prevOrigLine = segment.origLine;
      prevOrigCol = segment.origCol;
    });
  }

  return JSON.stringify({
    version: 3,
    file: "",
    sourceRoot: "",
    sources,
    sourcesContent,
    names: [],
    mappings,
  });
}

export function bundleTsx(
  entryPath,
  { autoMount = true, hmr = false, reuseProgram = false, check = true } = {}
) {
  const entryAbs = resolve(entryPath);
  const entryDir = dirname(entryAbs);
  const entryLabel = entryPath;
  const modules = new Map();
  const order = [];
  const diagnostics = [];

  const displayName = (module) => (module.isEntry ? entryLabel : module.id);

  const visit = (absPath) => {
    const key = ts.sys.useCaseSensitiveFileNames ? absPath : absPath.toLowerCase();
    if (modules.has(key)) return modules.get(key);
    let source;
    try {
      source = readFileSync(absPath, "utf8");
    } catch (err) {
      diagnostics.push({
        code: "APUS_MODULE_READ",
        message: `cannot read module \`${absPath}\`: ${err.message}`,
        line: 0,
        column: 0,
        file: absPath === entryAbs ? entryLabel : moduleIdFor(absPath, entryDir),
      });
      return null;
    }
    const sourceFile = ts.createSourceFile(
      absPath,
      source,
      ts.ScriptTarget.ES2022,
      true,
      scriptKindFor(absPath)
    );
    const module = {
      path: absPath,
      id: moduleIdFor(absPath, entryDir),
      source,
      sourceFile,
      deps: {},
      isEntry: absPath === entryAbs,
    };
    modules.set(key, module);
    order.push(module);
    for (const { specifier, node } of collectModuleSpecifiers(sourceFile)) {
      const resolved = resolveImportSpecifier(specifier, absPath);
      if (!resolved) {
        const pos = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile));
        diagnostics.push({
          code: "APUS_MODULE_UNKNOWN",
          message: `cannot resolve module "${specifier}"`,
          line: pos.line + 1,
          column: pos.character + 1,
          file: displayName(module),
        });
        continue;
      }
      module.deps[specifier] = resolved.external ? "@apus/runtime" : moduleIdFor(resolved.path, entryDir);
      if (!resolved.external) visit(resolved.path);
    }
    return module;
  };

  const entry = visit(entryAbs);
  if (!entry || diagnostics.length > 0) {
    return { code: "", map: null, diagnostics: dedupeDiagnostics(diagnostics), modules: order.map((m) => m.path) };
  }

  const compiledModules = [];
  for (const module of order) {
    const compiled = compileTsx(module.source, {
      filename: module.path,
      autoMount: autoMount && module.isEntry,
      hmr,
      reuseProgram: reuseProgram && module.isEntry,
      scope: module.id,
      check: check && module.isEntry,
    });
    for (const diagnostic of compiled.diagnostics) {
      diagnostics.push({ ...diagnostic, file: diagnostic.file ?? displayName(module) });
    }
    if (compiled.diagnostics.length > 0) continue;
    const esmCode = compiled.code
      .replace(/\r?\n?\/\/# sourceMappingURL=.*$/m, "")
      .replace(/\n$/, "");
    const downlevel = ts.transpileModule(esmCode, {
      fileName: module.path.endsWith(".tsx") ? module.path.replace(/\.tsx$/, ".js") : module.path,
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.CommonJS,
        jsx: ts.JsxEmit.Preserve,
        sourceMap: true,
      },
    });
    const cjsCode = downlevel.outputText
      .replace(/\r?\n?\/\/# sourceMappingURL=.*$/m, "")
      .replace(/\n$/, "");
    const esmMap = compiled.map ? JSON.parse(compiled.map) : { mappings: "" };
    const cjsMap = downlevel.sourceMapText
      ? JSON.parse(downlevel.sourceMapText)
      : { mappings: "" };
    compiledModules.push({
      module,
      bodyLines: cjsCode.split("\n"),
      lines: composeModuleMappings(esmMap, cjsMap),
    });
  }

  if (diagnostics.length > 0) {
    return { code: "", map: null, diagnostics: dedupeDiagnostics(diagnostics), modules: order.map((m) => m.path) };
  }

  const lines = [
    'import * as __apus_runtime from "@apus/runtime";',
    "const __apus_defs = Object.create(null);",
    "function __apus_define(id, deps, factory) { __apus_defs[id] = { deps, factory, exports: {}, loaded: false }; }",
    "function __apus_load(id) {",
    '  if (id === "@apus/runtime") return __apus_runtime;',
    "  const def = __apus_defs[id];",
    '  if (!def) throw new Error("module not found: " + id);',
    "  if (!def.loaded) { def.loaded = true; def.factory(def.exports, function (spec) { return __apus_load(Object.prototype.hasOwnProperty.call(def.deps, spec) ? def.deps[spec] : spec); }); }",
    "  return def.exports;",
    "}",
  ];
  const moduleMaps = [];
  for (let index = 0; index < compiledModules.length; index++) {
    const item = compiledModules[index];
    lines.push(
      `__apus_define(${JSON.stringify(item.module.id)}, ${JSON.stringify(item.module.deps)}, function (exports, require) {`
    );
    const startLine = lines.length;
    lines.push(...item.bodyLines);
    lines.push("});");
    moduleMaps.push({ lines: item.lines, startLine, sourceIndex: index });
  }
  lines.push(`__apus_load(${JSON.stringify(entry.id)});`);
  const code = `${lines.join("\n")}\n`;
  const map = composeBundleMap(
    moduleMaps,
    lines.length,
    compiledModules.map((item) => item.module.id),
    compiledModules.map((item) => item.module.source)
  );

  return {
    code,
    map,
    diagnostics: [],
    modules: order.map((m) => m.path),
  };
}

const cachedStaticSourceFiles = new Map();
let lastTypeCheckProgram = null;

function typeCheck(source, filename, reuseProgram = false) {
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
    if (samePath(fileName, sourcePath)) {
      return ts.createSourceFile(fileName, source, languageVersion, true, ts.ScriptKind.TSX);
    }
    if (samePath(fileName, JSX_SHIM_PATH)) {
      let cached = cachedStaticSourceFiles.get(JSX_SHIM_PATH);
      if (!cached) {
        cached = ts.createSourceFile(fileName, JSX_SHIM_SOURCE, languageVersion, true, ts.ScriptKind.TS);
        cachedStaticSourceFiles.set(JSX_SHIM_PATH, cached);
      }
      return cached;
    }
    if (!shouldCreateNewSourceFile && fileName.endsWith(".d.ts")) {
      const key = ts.sys.useCaseSensitiveFileNames ? fileName : fileName.toLowerCase();
      let cached = cachedStaticSourceFiles.get(key);
      if (!cached) {
        cached = defaultGetSourceFile(fileName, languageVersion, onError, shouldCreateNewSourceFile);
        if (cached) cachedStaticSourceFiles.set(key, cached);
      }
      return cached;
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
      if (name === "@apus/base" || name.startsWith("@apus/base/")) {
        const resolved = resolveImportSpecifier(name, containingFile);
        if (resolved && !resolved.external) {
          return {
            resolvedFileName: resolved.path,
            extension: extensionFor(resolved.path),
            isExternalLibraryImport: false,
          };
        }
      }
      return ts.resolveModuleName(name, containingFile, options, host).resolvedModule;
    });

  const program = ts.createProgram({
    rootNames: [sourcePath, JSX_SHIM_PATH],
    options,
    host,
    oldProgram: reuseProgram ? lastTypeCheckProgram ?? undefined : undefined,
  });
  if (reuseProgram) {
    lastTypeCheckProgram = program;
  }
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

export function compileTsx(
  source,
  {
    filename = "app.tsx",
    autoMount = true,
    hmr = false,
    reuseProgram = false,
    scope = null,
    check = true,
  } = {}
) {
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
      before: [createApusTransformer({ autoMount, hmr, scope })],
    },
  });

  const apusDiagnostics = validateApusSyntax(source, filename);
  const stylePositions = new Set(
    apusDiagnostics.filter((d) => d.code === "APUS_STYLE_UNKNOWN").map((d) => `${d.line}:${d.column}`)
  );
  const intrinsicPositions = new Set(
    apusDiagnostics
      .filter((d) => d.code === "APUS_INTRINSIC_REMOVED")
      .map((d) => `${d.line}:${d.column}`)
  );
  const typeDiagnostics = (check ? typeCheck(source, filename, reuseProgram) : []).filter(
    (d) =>
      !(d.code === 2353 && stylePositions.has(`${d.line}:${d.column}`)) &&
      !(d.code === 2339 && intrinsicPositions.has(`${d.line}:${d.column}`))
  );
  const diagnostics = dedupeDiagnostics([
    ...typeDiagnostics,
    ...apusDiagnostics,
    ...(result.diagnostics ?? []).map(toDiagnostic),
  ]);

  return {
    code: result.outputText,
    map: result.sourceMapText ?? null,
    diagnostics,
  };
}
