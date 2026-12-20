import ts from "typescript";

const INTRINSICS = new Set(["view", "text", "input", "image", "img"]);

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

    return (sourceFile) => {
      let usedView = false;
      let usedText = false;
      let usedInput = false;
      let usedImage = false;
      let defaultExportName = null;

      function transformChildren(children, visit) {
        const out = [];
        for (const child of children) {
          if (ts.isJsxText(child)) {
            const cleaned = normalizeJsxText(child.getText());
            if (cleaned.length > 0) {
              usedText = true;
              out.push(
                factory.createCallExpression(
                  factory.createIdentifier("__apus_text"),
                  undefined,
                  [factory.createStringLiteral(cleaned)]
                )
              );
            }
          } else if (ts.isJsxElement(child) || ts.isJsxSelfClosingElement(child) || ts.isJsxFragment(child)) {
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
          usedText = true;
          const contentExpr = buildTextContentExpr(factory, children, visit);
          const args = [contentExpr];
          if (attributes.properties.length > 0) {
            args.push(buildPropsObject(factory, attributes, visit, tag));
          }
          return factory.createCallExpression(
            factory.createIdentifier("__apus_text"),
            undefined,
            args
          );
        }

        if (tag === "input") {
          usedInput = true;
          const propsObj = buildPropsObject(factory, attributes, visit, tag);
          return factory.createCallExpression(
            factory.createIdentifier("__apus_input"),
            undefined,
            [propsObj]
          );
        }

        if (tag === "image" || tag === "img") {
          usedImage = true;
          const propsObj = buildPropsObject(factory, attributes, visit, tag);
          return factory.createCallExpression(
            factory.createIdentifier("__apus_image"),
            undefined,
            [propsObj]
          );
        }

        if (tag === "view") {
          usedView = true;
          const propsObj = buildPropsObject(factory, attributes, visit, tag);
          const childExprs = transformChildren(children, visit);
          return factory.createCallExpression(
            factory.createIdentifier("__apus_view"),
            undefined,
            [propsObj, ...childExprs]
          );
        }

        const propsObj = buildPropsObject(factory, attributes, visit, tag);
        const childExprs = transformChildren(children, visit);
        let childrenValue = null;
        if (childExprs.length > 0) {
          if (tag === "Show") {
            const arr = factory.createArrayLiteralExpression(childExprs, false);
            childrenValue = wrapGetter(factory, arr);
          } else {
            childrenValue = factory.createArrayLiteralExpression(childExprs, false);
          }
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
      const specifiers = [];
      if (usedView) {
        specifiers.push(
          factory.createImportSpecifier(
            false,
            factory.createIdentifier("view"),
            factory.createIdentifier("__apus_view")
          )
        );
      }
      if (usedText) {
        specifiers.push(
          factory.createImportSpecifier(
            false,
            factory.createIdentifier("text"),
            factory.createIdentifier("__apus_text")
          )
        );
      }
      if (usedInput) {
        specifiers.push(
          factory.createImportSpecifier(
            false,
            factory.createIdentifier("input"),
            factory.createIdentifier("__apus_input")
          )
        );
      }
      if (usedImage) {
        specifiers.push(
          factory.createImportSpecifier(
            false,
            factory.createIdentifier("image"),
            factory.createIdentifier("__apus_image")
          )
        );
      }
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

export function compileTsx(source, { filename = "app.tsx", autoMount = true } = {}) {
  const result = ts.transpileModule(source, {
    fileName: filename,
    reportDiagnostics: true,
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.Preserve,
    },
    transformers: {
      before: [createApusTransformer({ autoMount })],
    },
  });

  const diagnostics = (result.diagnostics ?? []).map((d) => {
    const message = ts.flattenDiagnosticMessageText(d.messageText, "\n");
    if (d.file && typeof d.start === "number") {
      const pos = d.file.getLineAndCharacterOfPosition(d.start);
      return {
        code: d.code,
        message,
        line: pos.line + 1,
        column: pos.character + 1,
      };
    }
    return { code: d.code, message, line: 0, column: 0 };
  });

  return {
    code: result.outputText,
    diagnostics,
  };
}
