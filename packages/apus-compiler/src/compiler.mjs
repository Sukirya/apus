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

const RUNTIME_TAGS = new Set(["View", "ScrollView", "Portal", "Text", "Input", "Image", "Show", "For", "VirtualFor"]);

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
const PROJECT_TYPES = fileURLToPath(new URL("./project.d.ts", import.meta.url));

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

function cleanJsxText(raw) {
  const lines = raw.split(/\r\n|\n|\r/);
  let lastNonEmptyLine = 0;
  for (let i = 0; i < lines.length; i++) {
    if (/[^ \t]/.test(lines[i])) lastNonEmptyLine = i;
  }
  let out = "";
  for (let i = 0; i < lines.length; i++) {
    const isFirstLine = i === 0;
    const isLastLine = i === lines.length - 1;
    let line = lines[i].replace(/\t/g, " ");
    if (!isFirstLine) line = line.replace(/^ +/, "");
    if (!isLastLine) line = line.replace(/ +$/, "");
    if (line.length > 0) {
      if (i !== lastNonEmptyLine) line += " ";
      out += line;
    }
  }
  return out;
}

const IDENT_RE = /^[A-Za-z_$][A-Za-z0-9_$]*$/;

function makeBuilders(factory) {
  const nameNode = (name) => (IDENT_RE.test(name) ? factory.createIdentifier(name) : factory.createStringLiteral(name));
  const arrow = (expr) =>
    factory.createArrowFunction(
      undefined,
      undefined,
      [],
      undefined,
      factory.createToken(ts.SyntaxKind.EqualsGreaterThanToken),
      expr
    );
  return {
    factory,
    str: (text) => factory.createStringLiteral(text),
    num: (value) => factory.createNumericLiteral(value),
    arr: (items) => factory.createArrayLiteralExpression(items, false),
    obj: (props) => factory.createObjectLiteralExpression(props, false),
    prop: (name, value) => factory.createPropertyAssignment(nameNode(name), value),
    getter: (name, expr) =>
      factory.createGetAccessorDeclaration(
        undefined,
        nameNode(name),
        [],
        undefined,
        factory.createBlock([factory.createReturnStatement(expr)], false)
      ),
    arrow,
    spread: (expr) => factory.createSpreadElement(expr),
    paren: (expr) => factory.createParenthesizedExpression(expr),
    bin: (left, op, right) => factory.createBinaryExpression(left, op, right),
  };
}

function classSpecToAst(b, compiled) {
  const pair = ([k, v]) => b.arr([b.str(k), b.str(v)]);
  const variants = compiled.variants.map(([conds, k, v]) =>
    b.arr([b.arr(conds.map((c) => b.str(c))), b.str(k), b.str(v)])
  );
  const props = [b.prop("b", b.arr(compiled.base.map(pair))), b.prop("v", b.arr(variants))];
  if (compiled.isGroup) props.push(b.prop("g", b.num(1)));
  return b.obj(props);
}

function walkClassValue(b, expr, ops) {
  const recurse = (node) => walkClassValue(b, node, ops);
  const { factory: f } = b;

  if (ts.isStringLiteralLike(expr)) return ops.literal(expr);
  if (ts.isIdentifier(expr) && expr.text === "undefined") return { node: expr, isStatic: true };
  if (ts.isAsExpression(expr) || ts.isSatisfiesExpression(expr)) return recurse(expr.expression);
  if (ts.isParenthesizedExpression(expr)) {
    const inner = recurse(expr.expression);
    return { node: b.paren(inner.node), isStatic: inner.isStatic };
  }
  if (ts.isArrayLiteralExpression(expr)) {
    let allStatic = true;
    const elements = expr.elements.map((el) => {
      if (ts.isSpreadElement(el)) {
        allStatic = false;
        return b.spread(ops.spread(el.expression));
      }
      const res = recurse(el);
      if (!res.isStatic) allStatic = false;
      return res.node;
    });
    return { node: b.arr(elements), isStatic: allStatic };
  }
  if (ts.isConditionalExpression(expr)) {
    const whenTrue = recurse(expr.whenTrue);
    const whenFalse = recurse(expr.whenFalse);
    return {
      node: f.createConditionalExpression(
        ops.visit(expr.condition),
        expr.questionToken,
        whenTrue.node,
        expr.colonToken,
        whenFalse.node
      ),
      isStatic: false,
    };
  }
  const opKind = ts.isBinaryExpression(expr) ? expr.operatorToken.kind : -1;
  if (
    opKind === ts.SyntaxKind.AmpersandAmpersandToken ||
    opKind === ts.SyntaxKind.BarBarToken ||
    opKind === ts.SyntaxKind.QuestionQuestionToken
  ) {
    const left = opKind === ts.SyntaxKind.AmpersandAmpersandToken ? ops.visit(expr.left) : recurse(expr.left).node;
    return { node: b.bin(left, expr.operatorToken, recurse(expr.right).node), isStatic: false };
  }
  if (isStaticExpr(expr)) return { node: expr, isStatic: true };
  return { node: ops.dynamic(expr), isStatic: false };
}

function transformClassValueExpr(b, expr, visit, knownTokens, literals) {
  return walkClassValue(b, expr, {
    visit,
    spread: visit,
    literal: (node) => ({
      node: classSpecToAst(b, compileClassString(node.text, { knownTokens })),
      isStatic: true,
    }),
    dynamic: (node) => literals.has(node.pos)
      ? classSpecToAst(b, compileClassString(literals.get(node.pos), { knownTokens }))
      : visit(node),
  });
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

function isJsxNode(node) {
  return ts.isJsxElement(node) || ts.isJsxSelfClosingElement(node) || ts.isJsxFragment(node);
}

function containsJsx(node) {
  if (!node) return false;
  if (isJsxNode(node)) return true;
  let found = false;
  ts.forEachChild(node, (child) => {
    if (!found && containsJsx(child)) found = true;
  });
  return found;
}

function extractKnownTokens(sourceFile, checker, tokens = new Set()) {
  const walk = (node) => {
    const theme = ts.isCallExpression(node) && ts.isIdentifier(node.expression) &&
      (node.expression.text === "defineTheme" || declarationOf(node.expression, checker)?.name?.text === "defineTheme");
    const value = theme ? node.arguments[0] :
      ts.isJsxAttribute(node) && node.name.text === "tokens" ? node.initializer?.expression : null;
    if (value) {
      const type = checker.getTypeAtLocation(value);
      for (const part of type.isUnion() ? type.types : [type]) {
        for (const prop of part.getProperties()) tokens.add(prop.name.replace(/^--/, ""));
      }
    }
    ts.forEachChild(node, walk);
  };
  walk(sourceFile);
  return tokens;
}

function buildTextContentExpr(factory, children, visit) {
  const parts = [];
  let hasDynamic = false;

  for (const child of children) {
    if (ts.isJsxText(child)) {
      const text = cleanJsxText(child.text);
      if (text.length > 0) parts.push(text);
    } else if (ts.isJsxExpression(child) && child.expression) {
      const visited = visit(child.expression);
      if (ts.isStringLiteralLike(visited) || ts.isNumericLiteral(visited)) {
        parts.push(visited.text);
      } else {
        hasDynamic = true;
        parts.push(visited);
      }
    }
  }

  if (parts.length === 0) return { expr: factory.createStringLiteral(""), dynamic: false };
  if (!hasDynamic) return { expr: factory.createStringLiteral(parts.join("")), dynamic: false };

  const terms = parts.map((p) => (typeof p === "string" ? factory.createStringLiteral(p) : p));
  let expr = terms[0];
  for (let i = 1; i < terms.length; i++) {
    expr = factory.createBinaryExpression(expr, ts.SyntaxKind.PlusToken, terms[i]);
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
    const access = IDENT_RE.test(binding.propKey)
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

  const shadowedNames = (node) => {
    const names = new Set();
    if (ts.isBlock(node)) {
      collectBlockDecls(node.statements, names);
    } else if (
      ts.isFunctionDeclaration(node) ||
      ts.isFunctionExpression(node) ||
      ts.isArrowFunction(node) ||
      ts.isMethodDeclaration(node)
    ) {
      if (node.name && ts.isIdentifier(node.name)) names.add(node.name.text);
      for (const p of node.parameters) collectPatternNames(p.name, names);
    } else if (ts.isCatchClause(node) && node.variableDeclaration) {
      collectPatternNames(node.variableDeclaration.name, names);
    } else if (ts.isForStatement(node) || ts.isForInStatement(node) || ts.isForOfStatement(node)) {
      if (node.initializer && ts.isVariableDeclarationList(node.initializer)) {
        for (const decl of node.initializer.declarations) collectPatternNames(decl.name, names);
      }
    } else {
      return null;
    }
    return names;
  };

  const replaceInNode = (node, shadowed) => {
    const names = shadowedNames(node);
    if (names) {
      const nextShadowed = new Set(shadowed);
      for (const name of names) nextShadowed.add(name);
      return ts.visitEachChild(node, (child) => replaceInNode(child, nextShadowed), context);
    }

    if (ts.isVariableDeclaration(node) || ts.isJsxAttribute(node)) {
      return ts.visitEachChild(node, child => child === node.initializer ? replaceInNode(child, shadowed) : child, context);
    }
    if (ts.isPropertyAccessExpression(node) || ts.isPropertyAssignment(node)) {
      return ts.visitEachChild(node, child => {
        if (child === node.name && !ts.isComputedPropertyName(child)) return child;
        return replaceInNode(child, shadowed);
      }, context);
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

    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      return ts.visitEachChild(node, child => child === node.attributes ? replaceInNode(child, shadowed) : child, context);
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
    const restPattern = factory.createArrayBindingPattern([
      factory.createOmittedExpression(),
      factory.createBindingElement(undefined, undefined, restName),
    ]);
    const keys = factory.createArrayLiteralExpression(pickedKeys.map(k => factory.createStringLiteral(k)));
    const split = factory.createCallExpression(factory.createIdentifier("__apus_splitProps"), undefined, [propsIdent, keys]);
    const declaration = factory.createVariableDeclaration(restPattern, undefined, undefined, split);
    const splitStmt = factory.createVariableStatement(undefined, factory.createVariableDeclarationList([declaration], ts.NodeFlags.Const));
    if (ts.isBlock(newBody)) {
      newBody = factory.updateBlock(newBody, [splitStmt, ...newBody.statements]);
    } else {
      newBody = factory.createBlock([splitStmt, factory.createReturnStatement(newBody)], true);
    }
  }

  return ts.visitEachChild(fnNode, child => {
    if (child === fnNode.body) return newBody;
    if (child !== firstParam) return child;
    return ts.visitEachChild(firstParam, part => part === firstParam.name ? propsIdent : part, context);
  }, context);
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
      const init = decl.initializer;
      if (
        !ts.isIdentifier(decl.name) ||
        !init ||
        !ts.isCallExpression(init) ||
        !ts.isIdentifier(init.expression) ||
        init.expression.text !== signalIdentName ||
        init.arguments.length !== 1
      ) {
        return decl;
      }
      const varName = decl.name.text;
      const idx = counts.get(varName) ?? 0;
      counts.set(varName, idx + 1);
      used.add("__hmrSignal");
      changed = true;
      const call = factory.createCallExpression(factory.createIdentifier("__apus___hmrSignal"), init.typeArguments, [
        factory.createStringLiteral(`${scopeName}:${varName}#${idx}`),
        init.arguments[0],
      ]);
      return factory.updateVariableDeclaration(decl, decl.name, decl.exclamationToken, decl.type, call);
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
    const b = makeBuilders(factory);
    const runtimeCall = (name, args) =>
      factory.createCallExpression(
        factory.createIdentifier(`__apus_${name}`),
        undefined,
        args
      );

    return (sourceFile) => {
      const used = new Set();
      const { knownTokens, literals } = options;
      const signalIdentName = options.hmr ? findImportedSignalName(sourceFile) : null;
      const moduleScope = options.scope ?? "module";
      let defaultExportName = null;

      const childrenProp = (value) => b.prop("children", value);
      const showProps = (when, branches) => runtimeCall("Show", [b.obj([
        b.getter("when", when),
        ...branches.map(([name, node]) => b.prop(name, b.arrow(b.arr([node])))),
      ])]);

      function transformChildExpr(expr, visit) {
        if (
          ts.isBinaryExpression(expr) &&
          expr.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken &&
          containsJsx(expr.right)
        ) {
          used.add("Show");
          return showProps(visit(expr.left), [["children", visit(expr.right)]]);
        }
        if (ts.isConditionalExpression(expr) && (containsJsx(expr.whenTrue) || containsJsx(expr.whenFalse))) {
          used.add("Show");
          return showProps(visit(expr.condition), [
            ["children", visit(expr.whenTrue)],
            ["fallback", visit(expr.whenFalse)],
          ]);
        }
        return visit(expr);
      }

      function transformChildren(children, visit) {
        const out = [];
        for (const child of children) {
          if (ts.isJsxText(child)) {
            const cleaned = cleanJsxText(child.text);
            if (cleaned.length > 0) {
              used.add("Text");
              out.push(runtimeCall("Text", [b.obj([childrenProp(b.str(cleaned))])]));
            }
          } else if (ts.isJsxElement(child) || ts.isJsxSelfClosingElement(child) || ts.isJsxFragment(child)) {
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
            chunks.push(b.obj(currentProps));
            currentProps = [];
          }
        };
        const push = (name, value) => currentProps.push(b.prop(name, value));

        for (const attr of attributes.properties) {
          if (ts.isJsxSpreadAttribute(attr)) {
            hasSpread = true;
            flushCurrent();
            chunks.push(visit(attr.expression));
            continue;
          }

          const name = attr.name.getText();
          if (!attr.initializer) {
            push(name, factory.createTrue());
            continue;
          }

          if (name === "class") {
            if (ts.isStringLiteral(attr.initializer)) {
              push(name, classSpecToAst(b, compileClassString(attr.initializer.text, { knownTokens })));
            } else if (ts.isJsxExpression(attr.initializer) && attr.initializer.expression) {
              const res = transformClassValueExpr(b, attr.initializer.expression, visit, knownTokens, literals);
              currentProps.push(
                res.isStatic ? b.prop(name, res.node) : b.getter(name, res.node)
              );
            }
            continue;
          }

          if (ts.isStringLiteral(attr.initializer)) {
            push(name, factory.createStringLiteral(attr.initializer.text));
            continue;
          }

          if (!ts.isJsxExpression(attr.initializer) || !attr.initializer.expression) continue;
          const inner = visit(attr.initializer.expression);

          if (tagText === "Show" && name === "fallback") {
            push(name, ts.isArrowFunction(inner) ? inner : b.arrow(inner));
            continue;
          }

          const keep =
            /^on[A-Z]/.test(name) ||
            ((tagText === "For" || tagText === "VirtualFor") && name === "key") ||
            isStaticExpr(inner) ||
            ts.isArrowFunction(inner) ||
            ts.isFunctionExpression(inner);
          if (keep) push(name, inner);
          else currentProps.push(b.getter(name, inner));
        }

        currentProps.push(...extraProps);

        if (!hasSpread) return b.obj(currentProps);
        flushCurrent();
        used.add("mergeProps");
        return runtimeCall("mergeProps", chunks);
      }

      function transformJsx(opening, children, visit) {
        const { tagName: tagNameNode, attributes } = opening;
        const tagText = tagNameNode.getText();
        const extraProps = [];
        if (options.sourceLocations && RUNTIME_TAGS.has(tagText)) {
          const { line, column } = positionAt(sourceFile, opening);
          const location = `${options.scope ?? sourceFile.fileName}:${line}:${column}`;
          extraProps.push(b.prop("data-apus-source", b.str(location)));
        }

        if (tagText === "Text") {
          const textContent = buildTextContentExpr(factory, children, visit);
          if (textContent.dynamic) {
            extraProps.push(b.getter("children", textContent.expr));
          } else if (children.length > 0) {
            extraProps.push(childrenProp(textContent.expr));
          }
        } else {
          const childExprs = transformChildren(children, visit);
          if (tagText === "For") {
            if (childExprs.length === 1) extraProps.push(childrenProp(childExprs[0]));
            else if (childExprs.length > 1) {
              extraProps.push(childrenProp(b.arr(childExprs)));
            }
          } else if (childExprs.length > 0) {
            const arr = b.arr(childExprs);
            const rootTag = tagText.split(".")[0];
            const customComponent = !RUNTIME_TAGS.has(tagText) && /^[A-Z]/.test(rootTag);
            const lazy = tagText === "Show" || tagText.endsWith(".Provider") || customComponent;
            extraProps.push(childrenProp(lazy ? b.arrow(arr) : arr));
          }
        }

        const propsExpr = buildPropsExpr(attributes, extraProps, tagText, visit);
        return factory.createCallExpression(tagNameToExpr(factory, tagNameNode), undefined, [propsExpr]);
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
          return transformJsx(node.openingElement, node.children, visit);
        }
        if (ts.isJsxSelfClosingElement(node)) {
          return transformJsx(node, [], visit);
        }
        if (ts.isJsxFragment(node)) {
          return b.arr(transformChildren(node.children, visit));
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
      if (shouldMount) used.add("mount");
      const specifiers = ["Text", "Show", "splitProps", "mergeProps", "__hmrSignal", "mount"]
        .filter(name => used.has(name))
        .map(name => factory.createImportSpecifier(false, factory.createIdentifier(name), factory.createIdentifier('__apus_' + name)));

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
        const mount = runtimeCall("mount", [factory.createIdentifier(defaultExportName)]);
        finalStatements.push(factory.createExpressionStatement(mount));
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

function diagnosticAt(sourceFile, code, message, node) {
  return { code, message, ...positionAt(sourceFile, node) };
}

function declarationOf(node, checker) {
  const symbol = checker.getSymbolAtLocation(node);
  return symbol && (symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol).valueDeclaration;
}

function constInitializer(node, checker) {
  const decl = declarationOf(node, checker);
  if (!decl || !ts.isVariableDeclaration(decl) || !(decl.parent.flags & ts.NodeFlags.Const)) return null;
  let value = decl.initializer;
  while (value && (ts.isParenthesizedExpression(value) || ts.isAsExpression(value) || ts.isSatisfiesExpression(value))) {
    value = value.expression;
  }
  return value;
}

function isPropsParameter(node, checker) {
  if (!ts.isIdentifier(node)) return false;
  const decl = declarationOf(node, checker);
  return decl && ts.isParameter(decl) && decl.parent.parameters[0] === decl;
}

function validateClassExpr(sourceFile, expr, knownTokens, diagnostics, checker, literals) {
  walkClassValue(makeBuilders(ts.factory), expr, {
    visit: (node) => node,
    spread: (node) => {
      diagnostics.push(diagnosticAt(sourceFile, "APUS_CLASS_SPREAD",
        "class arrays accept nested arrays directly. Remove the spread and use literal class entries", node));
      return node;
    },
    literal: (node) => {
      const { errors } = compileClassString(node.text, { knownTokens });
      for (const err of errors) diagnostics.push(diagnosticAt(sourceFile, err.code, err.message, node));
      return { node, isStatic: true };
    },
    dynamic: (node) => {
      if (ts.isPropertyAccessExpression(node) && node.name.text === "class" && isPropsParameter(node.expression, checker)) return node;
      if (ts.isIdentifier(node)) {
        const decl = declarationOf(node, checker);
        if (decl && ts.isBindingElement(decl) && decl.propertyName?.text === "class" && ts.isParameter(decl.parent.parent)) return node;
        const value = constInitializer(node, checker);
        if (value && ts.isStringLiteralLike(value)) {
          literals.set(node.pos, value.text);
          for (const err of compileClassString(value.text, { knownTokens }).errors) {
            diagnostics.push(diagnosticAt(sourceFile, err.code, err.message, node));
          }
          return node;
        }
      }
      diagnostics.push(
        diagnosticAt(
          sourceFile,
          "APUS_CLASS_DYNAMIC",
          "dynamic `class` values cannot be compiled; use string literals, arrays, conditionals, or logical expressions",
          node
        )
      );
      return node;
    },
  });
}

function validateStyleAttribute(sourceFile, attr, diagnostics) {
  const report = (key, node) =>
    diagnostics.push(diagnosticAt(sourceFile, "APUS_STYLE_UNKNOWN", `unknown style property \`${key}\``, node));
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

function validateJsxTextChildren(sourceFile, node, tag, diagnostics) {
  if (tag === "Text") return;
  for (const child of node.children ?? []) {
    if (ts.isJsxText(child) && cleanJsxText(child.text).length > 0) {
      diagnostics.push(
        diagnosticAt(sourceFile, "APUS_TEXT_CHILD", `raw text inside <${tag}> is not rendered; wrap it in <Text>`, child)
      );
    } else if (ts.isJsxExpression(child) && child.expression && ts.isStringLiteralLike(child.expression)) {
      diagnostics.push(
        diagnosticAt(
          sourceFile,
          "APUS_TEXT_CHILD",
          `string child inside <${tag}> is not rendered; wrap it in <Text>`,
          child.expression
        )
      );
    }
  }
}

function readsReactiveList(expr, checker) {
  if (ts.isParenthesizedExpression(expr) || ts.isAsExpression(expr)) return readsReactiveList(expr.expression, checker);
  if (ts.isPropertyAccessExpression(expr)) {
    return isPropsParameter(expr.expression, checker) || readsReactiveList(expr.expression, checker);
  }
  if (!ts.isCallExpression(expr)) return false;
  if (!ts.isPropertyAccessExpression(expr.expression)) return true;
  const receiver = expr.expression.expression;
  if (ts.isIdentifier(receiver) && ["Array", "Object"].includes(receiver.text)) return false;
  return readsReactiveList(expr.expression, checker) || !checker.isArrayType(checker.getTypeAtLocation(receiver));
}

function validateApusSyntax(sourceFile, knownTokens, checker, literals) {
  const diagnostics = [];
  const visit = (node) => {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tag = node.tagName.getText(sourceFile);
      if (REMOVED_INTRINSICS[tag]) {
        diagnostics.push(
          diagnosticAt(
            sourceFile,
            "APUS_INTRINSIC_REMOVED",
            `use \`<${REMOVED_INTRINSICS[tag]}>\` imported from "@apus/runtime" instead of \`<${tag}>\``,
            node.tagName
          )
        );
      }
      for (const attr of node.attributes.properties) {
        if (ts.isJsxSpreadAttribute(attr)) {
          const value = ts.isIdentifier(attr.expression) ? constInitializer(attr.expression, checker) : attr.expression;
          if (value && ts.isObjectLiteralExpression(value) && value.properties.some(p => p.name?.text === "class")) {
            diagnostics.push(diagnosticAt(sourceFile, "APUS_CLASS_SPREAD", "move class out of the spread and into a JSX class attribute", attr));
          }
          continue;
        }
        const attrName = attr.name.getText(sourceFile);
        if (attrName === "style") {
          validateStyleAttribute(sourceFile, attr, diagnostics);
        } else if (attrName === "class" && attr.initializer) {
          if (ts.isStringLiteral(attr.initializer)) {
            validateClassExpr(sourceFile, attr.initializer, knownTokens, diagnostics, checker, literals);
          } else if (ts.isJsxExpression(attr.initializer) && attr.initializer.expression) {
            validateClassExpr(sourceFile, attr.initializer.expression, knownTokens, diagnostics, checker, literals);
          }
        }
      }
    } else if (ts.isJsxExpression(node) && !ts.isJsxAttribute(node.parent) && node.expression) {
      const expr = node.expression;
      if (ts.isCallExpression(expr) && ts.isPropertyAccessExpression(expr.expression) &&
          expr.expression.name.text === "map" && containsJsx(expr) && readsReactiveList(expr.expression.expression, checker)) {
        diagnostics.push(diagnosticAt(sourceFile, "APUS_REACTIVE_MAP",
          "a JSX .map() runs only once. Use <For each={rows()}>{row => <Text>{row()}</Text>}</For> for updates, or store a static list in a const", expr));
      }
    } else if (ts.isJsxElement(node)) {
      validateJsxTextChildren(sourceFile, node, node.openingElement.tagName.getText(sourceFile), diagnostics);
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
  if (specifier === "@apus/icons") {
    base = resolve(APUS_ROOT, "packages", "apus-icons", "src", "index.tsx");
  } else if (specifier === "@apus/chat") {
    base = resolve(APUS_ROOT, "packages", "apus-chat", "src", "index.ts");
  } else if (specifier === "@apus/base") {
    base = BASE_ENTRY;
  } else if (specifier.startsWith("@apus/base/")) {
    base = resolve(BASE_PACKAGE_ROOT, "src", specifier.slice("@apus/base/".length));
  } else if (specifier.startsWith(".") || isAbsolute(specifier)) {
    base = resolve(dirname(containingFile), specifier);
    if (base.endsWith(".svg") || base.endsWith(".png")) {
      return { path: base, mime: base.endsWith(".svg") ? "image/svg+xml" : "image/png" };
    }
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
    } else if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      node.arguments.length === 1 &&
      ts.isStringLiteralLike(node.arguments[0])
    ) {
      found.push({ specifier: node.arguments[0].text, node: node.arguments[0] });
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
  let origLine = 0;
  let origCol = 0;
  return mappings.split(";").map(line => {
    const segments = [];
    let genCol = 0;
    for (const text of line.split(",")) {
      if (!text) continue;
      const [column, , lineDelta, colDelta] = decodeVlq(text);
      genCol += column;
      if (colDelta === undefined) continue;
      origLine += lineDelta;
      origCol += colDelta;
      segments.push({ genCol, origLine, origCol });
    }
    return segments;
  });
}

function composeModuleMappings(esmMap, cjsMap) {
  const original = decodeMappings(esmMap.mappings);
  return decodeMappings(cjsMap.mappings).map(line => {
    const mapped = [];
    for (const { genCol, origLine, origCol } of line) {
      const candidates = original[origLine];
      if (!candidates?.length) continue;
      const source = candidates.findLast(s => s.genCol <= origCol) ?? candidates[0];
      mapped.push({ ...source, genCol });
    }
    return mapped;
  });
}

function composeBundleMap(modules, lineCount) {
  const lines = Array(lineCount).fill("");
  let prevSource = 0;
  let prevLine = 0;
  let prevColumn = 0;
  modules.forEach(({ startLine, mappings }, source) => {
    mappings.forEach((segments, offset) => {
      let prevGenerated = 0;
      lines[startLine + offset] = segments.map(({ genCol, origLine, origCol }) => {
        const deltas = [genCol - prevGenerated, source - prevSource, origLine - prevLine, origCol - prevColumn];
        prevGenerated = genCol;
        prevSource = source;
        prevLine = origLine;
        prevColumn = origCol;
        return deltas.map(encodeVlq).join("");
      }).join(",");
    });
  });
  return JSON.stringify({
    version: 3,
    file: "",
    sourceRoot: "",
    sources: modules.map(item => item.module.id),
    sourcesContent: modules.map(item => item.module.source),
    names: [],
    mappings: lines.join(";"),
  });
}

export function bundleTsx(
  entryPath,
  { autoMount = true, hmr = false, sourceLocations = false, reuseProgram = false, check = true } = {}
) {
  const entryAbs = resolve(entryPath);
  const entryDir = dirname(entryAbs);
  const entryLabel = entryPath;
  const modules = new Map();
  const order = [];
  const diagnostics = [];

  const displayName = (module) => (module.isEntry ? entryLabel : module.id);

  const visit = (absPath, mime) => {
    const key = ts.sys.useCaseSensitiveFileNames ? absPath : absPath.toLowerCase();
    if (modules.has(key)) return modules.get(key);
    const id = moduleIdFor(absPath, entryDir);
    if (mime) {
      const asset = { path: absPath, id, deps: {}, source: null, mime };
      modules.set(key, asset);
      order.push(asset);
      return asset;
    }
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
      id,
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
      if (!resolved.external) visit(resolved.path, resolved.mime);
    }
    return module;
  };

  const entry = visit(entryAbs);
  if (!entry || diagnostics.length > 0) {
    return { code: "", map: null, diagnostics: dedupeDiagnostics(diagnostics), modules: order.map((m) => m.path) };
  }

  const program = createTypeProgram(entry.source, entry.path, reuseProgram, check);
  const knownTokens = new Set();
  for (const module of order) {
    const file = program.getSourceFile(module.path);
    if (file) extractKnownTokens(file, program.getTypeChecker(), knownTokens);
  }
  const compiledModules = [];
  for (const module of order) {
    if (module.mime) {
      try {
        const src = `data:${module.mime};base64,${readFileSync(module.path, "base64")}`;
        compiledModules.push({ module, bodyLines: [`exports.default = ${JSON.stringify(src)};`], mappings: [] });
      } catch (err) {
        diagnostics.push({ code: "APUS_MODULE_READ", message: err.message, file: module.id, line: 0, column: 0 });
      }
      continue;
    }
    const compiled = compileTsx(module.source, {
      filename: module.path,
      autoMount: autoMount && module.isEntry,
      hmr,
      program,
      knownTokens,
      scope: module.id,
      sourceLocations,
      check,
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
      mappings: composeModuleMappings(esmMap, cjsMap),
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
  for (const item of compiledModules) {
    lines.push(
      `__apus_define(${JSON.stringify(item.module.id)}, ${JSON.stringify(item.module.deps)}, function (exports, require) {`
    );
    item.startLine = lines.length;
    lines.push(...item.bodyLines);
    lines.push("});");
  }
  lines.push(`__apus_load(${JSON.stringify(entry.id)});`);
  const code = `${lines.join("\n")}\n`;
  const map = composeBundleMap(compiledModules, lines.length);

  return {
    code,
    map,
    diagnostics: [],
    modules: order.map((m) => m.path),
  };
}

const cachedStaticSourceFiles = new Map();
let lastTypeCheckProgram = null;

function createTypeProgram(source, filename, reuseProgram, check) {
  const sourcePath = resolve(filename);
  const options = { ...TYPE_CHECK_OPTIONS, noLib: !check, allowJs: true };
  const host = ts.createCompilerHost(options);
  const defaultGetSourceFile = host.getSourceFile.bind(host);
  const defaultFileExists = host.fileExists.bind(host);
  const defaultReadFile = host.readFile.bind(host);
  const virtualSource = (fileName) => {
    if (samePath(fileName, sourcePath)) {
      return { text: source, kind: scriptKindFor(filename) };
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
      return ts.createSourceFile(fileName, source, languageVersion, true, scriptKindFor(filename));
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
      if (name.startsWith("@apus/")) {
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
    rootNames: [sourcePath, PROJECT_TYPES],
    options,
    host,
    oldProgram: reuseProgram ? lastTypeCheckProgram ?? undefined : undefined,
  });
  if (reuseProgram) {
    lastTypeCheckProgram = program;
  }
  return program;
}

function typeCheck(program, sourceFile, entry) {
  const raw = [
    ...(entry ? program.getOptionsDiagnostics() : []),
    ...(entry ? program.getGlobalDiagnostics() : []),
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
    sourceLocations = false,
    check = true,
    program = createTypeProgram(source, filename, reuseProgram, check),
    knownTokens,
  } = {}
) {
  const checkedFile = program.getSourceFile(resolve(filename));
  const sourceFile = checkedFile ?? ts.createSourceFile(
    filename, source, ts.ScriptTarget.ES2022, true, scriptKindFor(filename)
  );
  knownTokens ??= extractKnownTokens(sourceFile, program.getTypeChecker());
  const literals = new Map();
  const apusDiagnostics = validateApusSyntax(sourceFile, knownTokens, program.getTypeChecker(), literals);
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
      before: [createApusTransformer({ autoMount, hmr, scope, sourceLocations, knownTokens, literals })],
    },
  });

  const positionsOf = (code) =>
    new Set(apusDiagnostics.filter((d) => d.code === code).map((d) => `${d.line}:${d.column}`));
  const stylePositions = positionsOf("APUS_STYLE_UNKNOWN");
  const intrinsicPositions = positionsOf("APUS_INTRINSIC_REMOVED");
  const entry = samePath(filename, program.getRootFileNames()[0]);
  const typeDiagnostics = (check && checkedFile ? typeCheck(program, sourceFile, entry) : []).filter(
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
