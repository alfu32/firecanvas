/**
 * Boundary validation for serialized UiNode props (D-014): every registry
 * entry declares a JSON Schema; props are validated *before* a real
 * component mounts. Unknown types / invalid props are rejected at the
 * boundary — scripts never reach the DOM directly.
 */

import type { UiNode } from "./types";

/** Minimal JSON Schema validator (same subset as the backend validator). */
export function validateAgainstSchema(
  value: unknown,
  schema: Record<string, unknown> | undefined,
  where_: string,
): string[] {
  if (!schema || Object.keys(schema).length === 0) return [];
  const errors: string[] = [];
  const type = schema.type as string | string[] | undefined;
  if (type) {
    const types = Array.isArray(type) ? type : [type];
    if (!types.some((t) => typeMatches(t, value))) {
      errors.push(`${where_}: expected ${types.join("|")}, got ${typeName(value)}`);
      return errors; // type failure makes deeper checks meaningless
    }
  }
  const enumVals = schema.enum as unknown[] | undefined;
  if (enumVals && !enumVals.some((v) => v === value)) {
    errors.push(`${where_}: value not in enum [${enumVals.join(", ")}]`);
  }
  if (isPlainObject(value) && isPlainObject(schema.properties)) {
    for (const [key, propSchema] of Object.entries(schema.properties)) {
      if (key in value) {
        errors.push(
          ...validateAgainstSchema(
            value[key],
            propSchema as Record<string, unknown>,
            `${where_}.${key}`,
          ),
        );
      }
    }
  }
  if (Array.isArray(value) && schema.items) {
    value.forEach((item, i) =>
      errors.push(
        ...validateAgainstSchema(
          item,
          schema.items as Record<string, unknown>,
          `${where_}[${i}]`,
        ),
      ),
    );
  }
  return errors;
}

/** Validate a whole node: known type + valid props. Returns error strings. */
export function validateNode(
  node: UiNode,
  hasType: (t: string) => boolean,
  schemaOf: (t: string) => Record<string, unknown> | undefined,
): string[] {
  if (!hasType(node.type)) {
    return [`unknown component type '${node.type}' (rejected at the registry boundary)`];
  }
  return validateAgainstSchema(node.props ?? {}, schemaOf(node.type), `props`);
}

function typeMatches(t: string, v: unknown): boolean {
  switch (t) {
    case "string":
      return typeof v === "string";
    case "number":
      return typeof v === "number" && Number.isFinite(v);
    case "integer":
      return typeof v === "number" && Number.isInteger(v);
    case "boolean":
      return typeof v === "boolean";
    case "array":
      return Array.isArray(v);
    case "object":
      return isPlainObject(v);
    case "null":
      return v === null;
    default:
      return true;
  }
}

function typeName(v: unknown): string {
  if (v === null) return "null";
  if (Array.isArray(v)) return "array";
  return typeof v;
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}
