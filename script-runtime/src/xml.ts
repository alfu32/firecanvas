//! `xml.parse` — a small, dependency-free XML reader for data feeds (D-029).
//! Reads elements, attributes, text, CDATA and the predefined/numeric
//! entities. DTDs are skipped and never expanded.

export interface XmlElement {
  name: string;
  attributes: Record<string, string>;
  /** Child elements, in document order. */
  children: XmlElement[];
  /** This element's own text (and CDATA), trimmed. */
  text: string;
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };

function decode(s: string): string {
  return s.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, body: string) => {
    if (body[0] !== "#") return ENTITIES[body] ?? whole;
    const code = body[1] === "x" || body[1] === "X" ? Number.parseInt(body.slice(2), 16) : Number(body.slice(1));
    return code >= 0 && code <= 0x10ffff ? String.fromCodePoint(code) : whole;
  });
}

const TOKEN =
  /<!--[\s\S]*?-->|<!\[CDATA\[([\s\S]*?)\]\]>|<\?[\s\S]*?\?>|<!DOCTYPE(?:[^[>]|\[[\s\S]*?\])*>|<\/\s*([^\s>]+)\s*>|<([^\s/>!?]+)((?:\s+[^\s=/>]+\s*=\s*(?:"[^"]*"|'[^']*'))*)\s*(\/?)>|([^<]+)|(<)/gi;
const ATTRIBUTE = /([^\s=/>]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;

/** Parse a document and return its root element. Throws on malformed input. */
export function parse(source: string): XmlElement {
  const stack: XmlElement[] = [];
  let root: XmlElement | null = null;
  for (const m of String(source).matchAll(TOKEN)) {
    const [, cdata, closing, opening, attrs, selfClosing, text, stray] = m;
    const parent = stack[stack.length - 1];
    if (stray !== undefined) throw new Error(`xml.parse: malformed markup at offset ${m.index}`);
    if (opening !== undefined) {
      const element: XmlElement = { name: opening, attributes: {}, children: [], text: "" };
      for (const a of (attrs ?? "").matchAll(ATTRIBUTE)) element.attributes[a[1]!] = decode(a[2] ?? a[3] ?? "");
      if (parent) parent.children.push(element);
      else if (root) throw new Error("xml.parse: more than one root element");
      else root = element;
      if (!selfClosing) stack.push(element);
    } else if (closing !== undefined) {
      const open = stack.pop();
      if (open?.name !== closing) {
        throw new Error(`xml.parse: </${closing}> does not close <${open?.name ?? "nothing"}>`);
      }
      open.text = open.text.trim();
    } else if (cdata !== undefined) {
      if (parent) parent.text += cdata;
    } else if (text !== undefined) {
      if (parent) parent.text += decode(text);
      else if (text.trim() !== "") throw new Error("xml.parse: text outside the root element");
    }
  }
  if (stack.length > 0) throw new Error(`xml.parse: <${stack[stack.length - 1]!.name}> is not closed`);
  if (!root) throw new Error("xml.parse: no root element");
  return root;
}

/** Every descendant (including `element`) named `name`. */
export function findAll(element: XmlElement, name: string): XmlElement[] {
  const out: XmlElement[] = [];
  const walk = (e: XmlElement) => {
    if (e.name === name) out.push(e);
    e.children.forEach(walk);
  };
  walk(element);
  return out;
}

export const xml = { parse, findAll } as const;
